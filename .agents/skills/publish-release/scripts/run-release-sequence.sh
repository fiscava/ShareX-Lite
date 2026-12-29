#!/usr/bin/env bash
set -euo pipefail

usage() {
  cat <<'USAGE'
Usage: run-release-sequence.sh [sequence-options] [-- bump-script-options]

Run the ShareX-Lite release flow in strict order:
  1) Git maintenance & clean-tree verification
  2) Changelog verification (`CHANGELOG.md`)
  3) Lock exact 40-char target SHA + Actions artifact storage check + build/test pre-check + version bump, commit, push, and tag (`vX.Y.Z`)
  4) Optional: monitor tag-triggered release workflow (`--monitor`, with hosted macOS outage retries and wedged sibling-job recovery)
  5) Verify ShareX-Lite release assets & standard release body
  6) Apply release channel policy (`--prerelease` / `--latest`)
  7) Publish external changelog repo if `--changelog-path` points outside this repo

Sequence options:
  --skip-maintenance             Skip Step 1 git pull/fetch prep
  --auto-commit                  Auto-commit dirty working tree before maintenance pull
  --assume-changelog-done        Skip Step 2 interactive prompt (still verifies CHANGELOG.md)
  --skip-changelog               Bypass Step 2 changelog verification and Step 7b push
  --changelog-path <path>        Path to changelog file (default: CHANGELOG.md)
  --no-changelog-push            Do not commit/push external changelog repo after release succeeds
  --expected-sha <40-hex>        Require HEAD to match this exact 40-char commit SHA before pre-checks
  --skip-storage-check           Bypass pre-tag Actions artifact storage check
  --storage-org <org>            GitHub org whose private repos are checked for Actions storage (default: ShareX)
  --storage-limit-mb <mb>        Max allowed private Actions artifact storage in MiB before aborting (default: 450)
  --skip-precheck                Skip cargo test / cargo check --release before bumping
  --monitor                      Poll the tag-triggered GitHub workflow until completion
  --monitor-interval <sec>       Poll interval in seconds (default: 120)
  --macos-retry-backoff <sec>    Backoff in seconds before retrying a hosted macOS runner outage (default: 60)
  --max-macos-retries <n>        Max hosted macOS runner outage retries; 0 means unlimited (default: 0)
  --wedged-timeout-min <min>     Minutes a job may sit on startup/checkout while a same-runner sibling finished fast (default: 10)
  --max-wedged-reruns <n>        Max automatic cancel+rerun attempts for wedged sibling jobs per run (default: 2)
  --release-wait <minutes>       Max minutes to wait for GitHub release creation (default: 30)
  --workflow <name>              GitHub workflow name or file for tag runs (default: Release)
  --assets <set>                 Required asset set: all, windows, windows-x64, linux, macos (default: all)
  --repo <owner/name>            GitHub repository override (default: inferred from origin URL)
  --push-remote <name>           Git remote for branch/tag push (default: origin)
  --branch <name>                Required branch name (default: main)
  --set-prerelease               Force GitHub release as pre-release
  --no-prerelease                Force GitHub release as stable (latest)
  --keep-draft                   Keep GitHub release in draft state instead of publishing
  -h, --help                     Show this help

Pass-through options for bump-version-commit-tag.sh:
  --bump <auto|x|y|z|major|minor|patch>, --version <X.Y.Z>, --no-bump,
  --summary <text>, --yes, --dry-run, --no-tag, --no-push, --allow-empty
USAGE
}

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" >/dev/null 2>&1 && pwd)"
# shellcheck source=resolve-github-repo.sh
source "$SCRIPT_DIR/resolve-github-repo.sh"
# shellcheck source=conventional-commits.sh
source "$SCRIPT_DIR/conventional-commits.sh"

require_cmd() {
  if ! command -v "$1" >/dev/null 2>&1; then
    echo "Error: required command not found: $1" >&2
    exit 1
  fi
}

read_workspace_version() {
  local cargo_toml="$1"
  python3 - "$cargo_toml" <<'PY'
import re
import sys
from pathlib import Path

text = Path(sys.argv[1]).read_text(encoding="utf-8")
in_section = False
for line in text.splitlines():
    stripped = line.strip()
    if stripped.startswith("["):
        in_section = (stripped == "[workspace.package]")
        continue
    if in_section:
        m = re.match(r'^version\s*=\s*"([0-9]+\.[0-9]+\.[0-9]+)"\s*(?:#.*)?$', stripped)
        if m:
            print(m.group(1))
            sys.exit(0)
print("Error: [workspace.package] version = \"X.Y.Z\" not found", file=sys.stderr)
sys.exit(1)
PY
}

passthrough_has_flag() {
  local flag="$1"
  local arg
  for arg in "${PASSTHROUGH_ARGS[@]+"${PASSTHROUGH_ARGS[@]}"}"; do
    if [[ "$arg" == "$flag" ]]; then
      return 0
    fi
  done
  return 1
}

passthrough_flag_value() {
  local flag="$1"
  local i
  local count=${#PASSTHROUGH_ARGS[@]}
  for ((i = 0; i < count; i++)); do
    if [[ "${PASSTHROUGH_ARGS[$i]}" == "$flag" && $((i + 1)) -lt $count ]]; then
      echo "${PASSTHROUGH_ARGS[$((i + 1))]}"
      return 0
    fi
  done
  return 1
}

resolve_release_target_version() {
  local current explicit bump major minor patch
  current="$(read_workspace_version "Cargo.toml")"

  explicit="$(passthrough_flag_value "--version" || true)"
  if [[ -n "$explicit" ]]; then
    if [[ ! "$explicit" =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]]; then
      echo "Error: invalid --version '$explicit'. Expected X.Y.Z" >&2
      exit 1
    fi
    RELEASE_TARGET_VERSION="$explicit"
    return 0
  fi

  if passthrough_has_flag "--no-bump"; then
    RELEASE_TARGET_VERSION="$current"
    return 0
  fi

  bump="$(passthrough_flag_value "--bump" || true)"
  if [[ -z "$bump" ]]; then
    read -r -p "Select bump type [auto, x=major, y=minor, z=patch] (default auto): " bump </dev/tty
    bump="${bump:-auto}"
    PASSTHROUGH_ARGS+=("--bump" "$bump")
  fi

  case "$(printf '%s' "$bump" | tr '[:upper:]' '[:lower:]')" in
    auto)
      bump="$(infer_semver_bump_from_commits "$(latest_version_commit_range)")"
      ;;
  esac

  IFS='.' read -r major minor patch <<< "$current"
  case "$(printf '%s' "$bump" | tr '[:upper:]' '[:lower:]')" in
    x|major) RELEASE_TARGET_VERSION="$((major + 1)).0.0" ;;
    y|minor) RELEASE_TARGET_VERSION="${major}.$((minor + 1)).0" ;;
    z|patch) RELEASE_TARGET_VERSION="${major}.${minor}.$((patch + 1))" ;;
    *)
      echo "Error: invalid bump type '$bump'. Use auto/x/y/z (or major/minor/patch)." >&2
      exit 1
      ;;
  esac
}

run_maintenance_step() {
  echo "Step 1: running git maintenance on branch '$TARGET_BRANCH'..."
  if [[ -n "$(git status --short)" ]]; then
    if [[ $AUTO_COMMIT -eq 1 ]]; then
      echo "Auto-committing pending changes before maintenance pull..."
      git add -A
      git commit -m "chore(release): commit pending changes before release maintenance"
    else
      echo "Error: working tree is dirty. Commit/stash changes or pass --auto-commit." >&2
      git status --short >&2
      exit 1
    fi
  fi

  git fetch --tags --quiet "$PUSH_REMOTE"
  git pull --ff-only "$PUSH_REMOTE" "$TARGET_BRANCH"
}

changelog_has_version_section() {
  local changelog="$1"
  local version="$2"
  local escaped="${version//./\\.}"
  grep -Eq "^## (\[ShareX-Lite ${escaped}\]|ShareX-Lite ${escaped}|\[ShareX ${escaped}\]|ShareX ${escaped}|\[v${escaped}\]|v${escaped})([^0-9.]|$)|\{#v${escaped}\}" "$changelog"
}

run_changelog_step() {
  local target_version="$1"
  local last_tag=""

  if [[ $SKIP_CHANGELOG -eq 1 ]]; then
    echo "Step 2 skipped by request (--skip-changelog)."
    return 0
  fi

  echo "Step 2: verifying changelog section for ShareX-Lite $target_version in $CHANGELOG_PATH..."
  if [[ $ASSUME_CHANGELOG_DONE -eq 0 ]]; then
    last_tag="$(git tag --merged HEAD --list 'v[0-9]*' --sort=-v:refname | head -n 1 || true)"
    echo "Changelog skill : $CHANGELOG_SKILL"
    echo "Changelog file  : $CHANGELOG_PATH"
    if [[ -n "$last_tag" ]]; then
      echo "Commit range    : $last_tag..HEAD"
      git --no-pager log "${last_tag}..HEAD" --no-merges --reverse --date=short --format='  %h | %an | %ad | %s'
    else
      echo "Commit range    : <no prior v* tag found>"
      git --no-pager log -n 30 --no-merges --reverse --date=short --format='  %h | %an | %ad | %s'
    fi
    echo "Write '## [ShareX-Lite ${target_version}](https://github.com/${GH_TARGET_REPO}/releases/tag/v${target_version}) - $(date +%Y-%m-%d)' in $CHANGELOG_PATH."
    read -r -p "Type 'done' after updating $CHANGELOG_PATH: " response </dev/tty
    if [[ "$response" != "done" ]]; then
      echo "Aborted: changelog step not confirmed."
      exit 1
    fi
  fi

  if [[ ! -f "$CHANGELOG_PATH" ]]; then
    echo "Error: changelog file not found: $CHANGELOG_PATH (pass --changelog-path or --skip-changelog)." >&2
    exit 1
  fi

  if ! changelog_has_version_section "$CHANGELOG_PATH" "$target_version"; then
    echo "Error: $CHANGELOG_PATH has no section for ShareX-Lite $target_version / v$target_version." >&2
    echo "Update $CHANGELOG_PATH first, or pass --skip-changelog to bypass." >&2
    exit 1
  fi

  echo "Step 2 verified: $CHANGELOG_PATH contains ShareX-Lite $target_version."
}

LOCKED_BASE_SHA=""
LOCKED_REMOTE_SHA=""

lock_target_commit_sha() {
  local head_sha="" remote_sha=""

  if ! passthrough_has_flag "--dry-run" && ! passthrough_has_flag "--no-push"; then
    git fetch --tags --quiet "$PUSH_REMOTE"
  fi

  head_sha="$(git rev-parse --verify HEAD 2>/dev/null || true)"
  if [[ ! "$head_sha" =~ ^[0-9a-f]{40}$ ]]; then
    echo "Error: could not resolve 40-char HEAD commit SHA (got: '$head_sha')." >&2
    exit 1
  fi

  if [[ -n "$EXPECTED_SHA" && "$head_sha" != "$EXPECTED_SHA" ]]; then
    echo "Error: HEAD ($head_sha) does not match --expected-sha ($EXPECTED_SHA)." >&2
    exit 1
  fi

  remote_sha="$(git rev-parse --verify "refs/remotes/${PUSH_REMOTE}/${TARGET_BRANCH}" 2>/dev/null || true)"
  if [[ -n "$remote_sha" ]]; then
    if ! git merge-base --is-ancestor "$remote_sha" "$head_sha"; then
      echo "Error: unexpected drift on ${PUSH_REMOTE}/${TARGET_BRANCH} (${remote_sha}) is not an ancestor of HEAD (${head_sha}). Pull and re-verify before tagging." >&2
      exit 1
    fi
  fi

  LOCKED_BASE_SHA="$head_sha"
  LOCKED_REMOTE_SHA="$remote_sha"
  echo "Locked target SHA : $LOCKED_BASE_SHA (remote ${PUSH_REMOTE}/${TARGET_BRANCH}: ${LOCKED_REMOTE_SHA:-none})"
}

verify_locked_commit_sha() {
  local current_head="" live_remote_sha=""

  current_head="$(git rev-parse --verify HEAD 2>/dev/null || true)"
  if [[ "$current_head" != "$LOCKED_BASE_SHA" ]]; then
    echo "Error: unexpected HEAD drift during pre-checks (locked $LOCKED_BASE_SHA, now $current_head)." >&2
    exit 1
  fi

  if passthrough_has_flag "--dry-run" || passthrough_has_flag "--no-push"; then
    return 0
  fi

  if [[ -n "$LOCKED_REMOTE_SHA" ]]; then
    live_remote_sha="$(git ls-remote "$PUSH_REMOTE" "refs/heads/${TARGET_BRANCH}" 2>/dev/null | awk 'NR==1 {print $1}')"
    if [[ -n "$live_remote_sha" && "$live_remote_sha" != "$LOCKED_REMOTE_SHA" ]]; then
      echo "Error: unexpected drift on remote ${PUSH_REMOTE}/${TARGET_BRANCH} during pre-checks (locked $LOCKED_REMOTE_SHA, now $live_remote_sha)." >&2
      exit 1
    fi
  fi
}

run_storage_check_step() {
  if [[ $SKIP_STORAGE_CHECK -eq 1 ]]; then
    echo "Step 3 storage check skipped (--skip-storage-check)."
    return 0
  fi
  if passthrough_has_flag "--dry-run"; then
    echo "[dry-run] Would check Actions artifact storage on $GH_TARGET_REPO and private repos in $STORAGE_ORG (limit: ${STORAGE_LIMIT_MB} MiB)."
    return 0
  fi

  require_cmd gh
  echo "Step 3 storage check: checking Actions artifact storage on $GH_TARGET_REPO and private repos in $STORAGE_ORG..."
  python3 - "$GH_TARGET_REPO" "$STORAGE_ORG" "$STORAGE_LIMIT_MB" <<'PY'
import concurrent.futures
import json
import subprocess
import sys

target_repo = sys.argv[1]
storage_org = sys.argv[2]
limit_mb = int(sys.argv[3])
warn_mb = int(limit_mb * 0.75)

def gh_api_pages(endpoint):
    proc = subprocess.run(
        ["gh", "api", "--paginate", endpoint],
        capture_output=True,
        text=True,
    )
    if proc.returncode != 0:
        raise RuntimeError(f"gh api {endpoint} failed: {proc.stderr.strip() or proc.stdout.strip()}")
    raw = proc.stdout
    dec = json.JSONDecoder()
    idx = 0
    pages = []
    while idx < len(raw):
        while idx < len(raw) and raw[idx].isspace():
            idx += 1
        if idx >= len(raw):
            break
        obj, end = dec.raw_decode(raw, idx)
        pages.append(obj)
        idx = end
    return pages

def repo_active_artifacts(repo):
    count = 0
    total_bytes = 0
    for page in gh_api_pages(f"repos/{repo}/actions/artifacts?per_page=100"):
        for art in page.get("artifacts", []):
            if not art.get("expired", False):
                count += 1
                total_bytes += int(art.get("size_in_bytes", 0))
    return repo, count, total_bytes

try:
    repo_meta = gh_api_pages(f"repos/{target_repo}")[0]
    target_is_private = bool(repo_meta.get("private", False))
    _, target_count, target_bytes = repo_active_artifacts(target_repo)
    target_mb = target_bytes / (1024 * 1024)
    visibility = "private" if target_is_private else "public"
    print(f"  Target repo {target_repo} ({visibility}): {target_count} active artifacts ({target_mb:.1f} MiB)")
    if not target_is_private and target_mb >= 5120:
        print(
            f"  Warning: public repo {target_repo} holds {target_mb:.1f} MiB of active artifacts; check retention-days settings.",
            file=sys.stderr,
        )

    private_repos = []
    if storage_org:
        for page in gh_api_pages(f"orgs/{storage_org}/repos?type=private&per_page=100"):
            if isinstance(page, list):
                for item in page:
                    full_name = item.get("full_name")
                    if full_name:
                        private_repos.append(full_name)

    results = {}
    if private_repos:
        with concurrent.futures.ThreadPoolExecutor(max_workers=4) as pool:
            for repo, cnt, size_b in pool.map(repo_active_artifacts, private_repos):
                results[repo] = (cnt, size_b)

    private_total_bytes = sum(size_b for _, size_b in results.values())
    if target_is_private and target_repo not in results:
        private_total_bytes += target_bytes

    for repo in sorted(results):
        cnt, size_b = results[repo]
        if cnt > 0:
            print(f"  Private repo {repo}: {cnt} active artifacts ({size_b / (1024 * 1024):.1f} MiB)")

    private_total_mb = private_total_bytes / (1024 * 1024)
    print(f"  Private Actions artifact storage ({storage_org}): {private_total_mb:.1f} MiB / {limit_mb} MiB limit")

    if private_total_mb >= limit_mb:
        print(
            f"Error: private Actions artifact storage ({private_total_mb:.1f} MiB) meets or exceeds {limit_mb} MiB limit. "
            "Prune old artifacts or move large handoffs to draft staging releases before tagging.",
            file=sys.stderr,
        )
        sys.exit(1)
    if private_total_mb >= warn_mb:
        print(
            f"Warning: private Actions artifact storage ({private_total_mb:.1f} MiB) is nearing the {limit_mb} MiB limit.",
            file=sys.stderr,
        )
except RuntimeError as exc:
    print(f"Error: pre-tag Actions artifact storage check failed: {exc}", file=sys.stderr)
    sys.exit(1)
PY
}

warn_manual_gates_upfront() {
  local workflow_file=".github/workflows/build.yml"
  if [[ -f "$workflow_file" ]] && grep -q "windows-signing" "$workflow_file"; then
    echo "Manual gate notice: 'windows-package' uses protected GitHub Environment 'windows-signing'."
    echo "  Mike's manual approval click in GitHub Actions will be required ~20 min after tag push."
    echo "  Policy: one clear owner \"ship it\" covers the full prepare, tag, watch, verify, and publish loop."
  fi
}

run_precheck_step() {
  if [[ $SKIP_PRECHECK -eq 1 ]]; then
    echo "Step 3 pre-check skipped (--skip-precheck)."
    return 0
  fi
  if passthrough_has_flag "--dry-run"; then
    echo "[dry-run] Would run: cargo test --workspace --lib --tests --bins --locked --profile ci"
    echo "[dry-run] Would run: cargo check --release -p sharex -p sharex-trigger --locked"
    echo "[dry-run] Would run: python3 scripts/third-party-notices.py --check"
    return 0
  fi

  echo "Step 3 pre-check: running workspace tests (--profile ci) and release compile check..."
  cargo test --workspace --lib --tests --bins --locked --profile ci
  cargo check --release -p sharex -p sharex-trigger --locked
  python3 scripts/third-party-notices.py --check
}

find_tag_run_id() {
  local workflow_name="$1"
  local tag_name="$2"
  local gh_repo="$3"
  local attempt=1
  local max_attempts=30
  local run_id=""
  local dispatched=0

  while [[ $attempt -le $max_attempts ]]; do
    run_id="$(gh run list \
      --repo "$gh_repo" \
      --workflow "$workflow_name" \
      --limit 50 \
      --json databaseId,headBranch,conclusion \
      --jq "map(select(.headBranch==\"$tag_name\" and .conclusion != \"cancelled\" and .conclusion != \"failure\"))[0].databaseId // empty" 2>/dev/null || true)"

    if [[ -n "$run_id" ]]; then
      echo "$run_id"
      return 0
    fi

    if [[ $attempt -eq 3 && $dispatched -eq 0 ]]; then
      echo "No push-triggered run detected for $tag_name; dispatching build.yml via workflow_dispatch (dry_run=false)..." >&2
      gh workflow run build.yml --repo "$gh_repo" --ref "$tag_name" -f dry_run=false >/dev/null 2>&1 || true
      dispatched=1
    fi

    echo "Waiting for workflow '$workflow_name' run on $tag_name (attempt $attempt/$max_attempts)..." >&2
    sleep 10
    attempt=$((attempt + 1))
  done

  return 1
}

detect_wedged_sibling_job() {
  local jobs_json="$1"
  local wedged_timeout_sec="$2"
  local fast_sibling_sec="${3:-120}"

  printf '%s' "$jobs_json" | python3 -c '
import datetime
import json
import os
import re
import sys

wedged_timeout = int(sys.argv[1])
fast_sibling_limit = int(sys.argv[2])
now_override = os.environ.get("SHAREX_RELEASE_NOW_EPOCH", "").strip()
now_ts = float(now_override) if now_override else datetime.datetime.now(datetime.timezone.utc).timestamp()

raw = sys.stdin.read()
dec = json.JSONDecoder()
idx = 0
jobs = []
while idx < len(raw):
    while idx < len(raw) and raw[idx].isspace():
        idx += 1
    if idx >= len(raw):
        break
    obj, end = dec.raw_decode(raw, idx)
    idx = end
    if isinstance(obj, dict):
        jobs.extend(obj.get("jobs", []))

def parse_ts(val):
    if not val:
        return None
    try:
        return datetime.datetime.fromisoformat(val.replace("Z", "+00:00")).timestamp()
    except ValueError:
        return None

def base_job_name(name):
    return re.sub(r"\s+\([^)]+\)$", "", (name or "").strip())

def is_startup_or_checkout_step(name):
    low = (name or "").strip().lower()
    return low == "set up job" or "actions/checkout" in low

def sibling_finished_fast(job):
    start_ts = parse_ts(job.get("started_at"))
    if start_ts is None:
        return False
    status = job.get("status")
    conclusion = job.get("conclusion")
    if status == "completed" and conclusion == "success":
        end_ts = parse_ts(job.get("completed_at"))
        if end_ts is not None and (end_ts - start_ts) < fast_sibling_limit:
            return True
    if conclusion in ("failure", "cancelled", "timed_out"):
        return False
    steps = job.get("steps") or []
    checkout_end = None
    progressed_past = False
    for st in steps:
        sname = st.get("name") or ""
        if "actions/checkout" in sname.lower() and st.get("status") == "completed" and st.get("conclusion") == "success":
            checkout_end = parse_ts(st.get("completed_at"))
        elif not is_startup_or_checkout_step(sname) and (st.get("started_at") or st.get("status") in ("in_progress", "completed")):
            progressed_past = True
    if checkout_end is not None and (progressed_past or (status == "completed" and conclusion == "success")):
        if (checkout_end - start_ts) < fast_sibling_limit:
            return True
    return False

def wedged_phase_and_elapsed(job):
    status = job.get("status")
    # Never treat environment-approval waits ("waiting") as wedged runners.
    if status not in ("in_progress", "queued"):
        return None, 0
    steps = job.get("steps") or []
    phase = "startup"
    for st in steps:
        sname = st.get("name") or ""
        sstatus = st.get("status") or ""
        if not is_startup_or_checkout_step(sname):
            if st.get("started_at") or sstatus in ("in_progress", "completed"):
                return None, 0
        else:
            if "actions/checkout" in sname.lower() and (st.get("started_at") or sstatus == "in_progress"):
                phase = "actions/checkout"
    ref_ts = parse_ts(job.get("started_at")) if status == "in_progress" else parse_ts(job.get("created_at"))
    if ref_ts is None:
        return None, 0
    elapsed = int(now_ts - ref_ts)
    if elapsed > wedged_timeout:
        return phase, elapsed
    return None, elapsed

groups = {}
for job in jobs:
    labels = tuple(sorted(job.get("labels") or []))
    bname = base_job_name(job.get("name"))
    if not labels or not bname:
        continue
    groups.setdefault((bname, labels), []).append(job)

wedged = None
for (_bname, _labels), group_jobs in groups.items():
    if len(group_jobs) < 2:
        continue
    fast_siblings = [j for j in group_jobs if sibling_finished_fast(j)]
    if not fast_siblings:
        continue
    for cand in group_jobs:
        if cand in fast_siblings:
            continue
        phase, elapsed = wedged_phase_and_elapsed(cand)
        if phase is not None:
            sib = fast_siblings[0]
            wedged = {
                "id": cand.get("id"),
                "name": cand.get("name"),
                "phase": phase,
                "elapsed_sec": elapsed,
                "sibling": sib.get("name"),
            }
            break
    if wedged is not None:
        break

other_active = []
if wedged is not None:
    for job in jobs:
        if job.get("id") == wedged["id"]:
            continue
        if job.get("status") != "completed":
            other_active.append(job.get("name") or str(job.get("id")))

print(json.dumps({"wedged": wedged, "other_active_jobs": other_active}))
' "$wedged_timeout_sec" "$fast_sibling_sec"
}

monitor_release_run() {
  local run_id="$1"
  local interval="$2"
  local gh_repo="$3"
  local retry_backoff="${4:-${MACOS_RETRY_BACKOFF:-60}}"
  local max_retries="${5:-${MAX_MACOS_RETRIES:-0}}"
  local line="" status="" conclusion="" run_url="" run_attempt=1
  local jobs_raw="" jobs_json="" verdict_json="" retryable="false" bad_macos_summary=""
  local failed_job_id="" failed_job_name="" log_file=""
  local wedged_result="" wedged_id="" wedged_name="" wedged_phase="" wedged_elapsed="" wedged_sibling=""
  local other_active="" wedged_reruns=0 wedged_timeout_sec=$(( WEDGED_TIMEOUT_MIN * 60 ))
  local macos_retries=0 retry_label=""
  local rerun_poll_sec="${SHAREX_RELEASE_CANCEL_POLL_SEC:-5}"
  local wait_attempt=0 max_wait_attempts=30 new_line="" new_status="" new_attempt=""

  if [[ -z "${SHAREX_RELEASE_CANCEL_POLL_SEC:-}" && "$interval" -lt "$rerun_poll_sec" ]]; then
    rerun_poll_sec="$interval"
  fi

  require_cmd jq

  while true; do
    if ! line="$(gh api "repos/${gh_repo}/actions/runs/${run_id}" --jq '[.status, (.conclusion // "n/a"), (.html_url // ""), (.run_attempt // 1)] | @tsv')"; then
      echo "Error: failed to fetch workflow run $run_id." >&2
      return 1
    fi
    IFS=$'\t' read -r status conclusion run_url run_attempt <<< "$line"
    echo "Run $run_id (attempt $run_attempt): status=$status conclusion=$conclusion url=$run_url"

    if [[ "$status" == "completed" ]]; then
      if [[ "$conclusion" == "success" ]]; then
        echo "Release workflow succeeded."
        return 0
      fi

      if ! jobs_raw="$(gh api --paginate "repos/${gh_repo}/actions/runs/${run_id}/jobs?per_page=100")"; then
        echo "Error: failed to fetch jobs for workflow run $run_id." >&2
        return 1
      fi
      jobs_json="$(printf '%s' "$jobs_raw" | jq -s '{jobs: (map(.jobs // []) | add // [])}')"

      verdict_json="$(printf '%s' "$jobs_json" | jq -c --arg run_conclusion "$conclusion" '
        def is_macos: ((.name // "") | ascii_downcase | test("macos"));
        def is_bad: ((.conclusion // "") as $c | $c == "failure" or $c == "cancelled" or $c == "timed_out" or $c == "startup_failure");
        def is_outage:
          (((.steps // []) | map(select(.conclusion == "failure")) | length) == 0) and
          (
            ((.runner_name // "") == "") or
            (((.steps // []) | length) == 0)
          );
        (.jobs // []) as $jobs |
        ($jobs | map(select((is_macos | not) and is_bad))) as $bad_non_macos |
        ($jobs | map(select(is_macos and is_bad))) as $bad_macos |
        {
          retryable: ($run_conclusion != "cancelled" and ($bad_non_macos | length) == 0 and ($bad_macos | length) > 0 and ($bad_macos | all(is_outage))),
          bad_macos_summary: ($bad_macos | map("\(.name) (\(.id): \(.conclusion))") | join(", ")),
          first_failed_id: (($bad_non_macos + $bad_macos)[0].id // ""),
          first_failed_name: (($bad_non_macos + $bad_macos)[0].name // "")
        }
      ')"

      retryable="$(printf '%s' "$verdict_json" | jq -r '.retryable')"
      bad_macos_summary="$(printf '%s' "$verdict_json" | jq -r '.bad_macos_summary')"
      failed_job_id="$(printf '%s' "$verdict_json" | jq -r '.first_failed_id')"
      failed_job_name="$(printf '%s' "$verdict_json" | jq -r '.first_failed_name')"

      if [[ "$retryable" == "true" ]]; then
        if [[ "$max_retries" -gt 0 && "$macos_retries" -ge "$max_retries" ]]; then
          echo "Reached --max-macos-retries ($max_retries) after hosted macOS runner outage on run $run_id: $bad_macos_summary" >&2
        else
          macos_retries=$((macos_retries + 1))
          if [[ "$max_retries" -gt 0 ]]; then
            retry_label="${macos_retries}/${max_retries}"
          else
            retry_label="${macos_retries}"
          fi
          echo "Detected transient hosted macOS runner outage (retry $retry_label, prev_attempt=$run_attempt, backoff=${retry_backoff}s): $bad_macos_summary"
          sleep "$retry_backoff"
          echo "Triggering rerun of failed jobs for run $run_id..."
          if ! gh run rerun "$run_id" --failed --repo "$gh_repo"; then
            echo "Error: failed to rerun workflow run $run_id." >&2
            return 1
          fi

          wait_attempt=1
          while [[ $wait_attempt -le $max_wait_attempts ]]; do
            sleep "$rerun_poll_sec"
            new_line="$(gh api "repos/${gh_repo}/actions/runs/${run_id}" --jq '[.status, (.run_attempt // 1)] | @tsv' 2>/dev/null || true)"
            if [[ -n "$new_line" ]]; then
              IFS=$'\t' read -r new_status new_attempt <<< "$new_line"
              if [[ "$new_status" != "completed" ]] || { [[ "$new_attempt" =~ ^[0-9]+$ ]] && [[ "$new_attempt" -gt "$run_attempt" ]]; }; then
                echo "Rerun started for run $run_id (status=$new_status attempt=$new_attempt)."
                break
              fi
            fi
            wait_attempt=$((wait_attempt + 1))
          done
          if [[ $wait_attempt -gt $max_wait_attempts ]]; then
            echo "Error: timed out waiting for rerun of run $run_id to advance past attempt $run_attempt." >&2
            return 1
          fi
          continue
        fi
      fi

      if [[ -n "$failed_job_id" ]]; then
        log_file="release-run-${run_id}-job-${failed_job_id}.log"
        echo "First failing job: ${failed_job_name:-unknown} ($failed_job_id)" >&2
        gh run view "$run_id" --repo "$gh_repo" --job "$failed_job_id" --log > "$log_file" 2>&1 || true
        echo "Saved failing job log to: $log_file" >&2
      fi
      return 1
    fi

    jobs_json="$(gh api --paginate "repos/${gh_repo}/actions/runs/${run_id}/jobs?per_page=100" 2>/dev/null || true)"
    if [[ -n "$jobs_json" ]]; then
      wedged_result="$(detect_wedged_sibling_job "$jobs_json" "$wedged_timeout_sec" 120 || true)"
      wedged_id="$(printf '%s' "$wedged_result" | jq -r '.wedged.id // empty' 2>/dev/null || true)"
      if [[ -n "$wedged_id" ]]; then
        wedged_name="$(printf '%s' "$wedged_result" | jq -r '.wedged.name')"
        wedged_phase="$(printf '%s' "$wedged_result" | jq -r '.wedged.phase')"
        wedged_elapsed="$(printf '%s' "$wedged_result" | jq -r '.wedged.elapsed_sec')"
        wedged_sibling="$(printf '%s' "$wedged_result" | jq -r '.wedged.sibling')"
        other_active="$(printf '%s' "$wedged_result" | jq -r '.other_active_jobs | join(", ")')"

        if [[ $wedged_reruns -ge $MAX_WEDGED_RERUNS ]]; then
          echo "Warning: wedged job '${wedged_name}' (${wedged_id}) stuck ${wedged_elapsed}s on ${wedged_phase}, but max wedged reruns (${MAX_WEDGED_RERUNS}) reached." >&2
        elif [[ -n "$other_active" ]]; then
          echo "Warning: wedged job '${wedged_name}' (${wedged_id}) stuck ${wedged_elapsed}s on ${wedged_phase} while sibling '${wedged_sibling}' finished fast; waiting for active peer jobs (${other_active}) before cancelling and rerunning." >&2
        else
          echo "Wedged job detected: '${wedged_name}' (job ${wedged_id}) stuck ${wedged_elapsed}s on ${wedged_phase} while sibling '${wedged_sibling}' finished in <2m. Cancelling and rerunning single job..." >&2
          if gh run cancel "$run_id" --repo "$gh_repo" >/dev/null 2>&1; then
            wait_attempt=1
            new_status=""
            while [[ $wait_attempt -le 18 ]]; do
              new_status="$(gh api "repos/${gh_repo}/actions/runs/${run_id}" --jq '.status' 2>/dev/null || true)"
              [[ "$new_status" == "completed" ]] && break
              sleep "$rerun_poll_sec"
              wait_attempt=$((wait_attempt + 1))
            done
            if [[ "$new_status" == "completed" ]]; then
              if gh run rerun "$run_id" --repo "$gh_repo" --job "$wedged_id" >/dev/null 2>&1; then
                wedged_reruns=$((wedged_reruns + 1))
                echo "Triggered single-job rerun for '${wedged_name}' (job ${wedged_id}, recovery ${wedged_reruns}/${MAX_WEDGED_RERUNS})." >&2
                # Wait briefly for GitHub to transition the run out of completed or increment run_attempt.
                wait_attempt=1
                while [[ $wait_attempt -le 6 ]]; do
                  new_line="$(gh api "repos/${gh_repo}/actions/runs/${run_id}" --jq '[.status, (.run_attempt // 1)] | @tsv' 2>/dev/null || true)"
                  if [[ -n "$new_line" ]]; then
                    IFS=$'\t' read -r new_status new_attempt <<< "$new_line"
                    if [[ "$new_status" != "completed" ]] || { [[ "$new_attempt" =~ ^[0-9]+$ ]] && [[ "$new_attempt" -gt "$run_attempt" ]]; }; then
                      break
                    fi
                  fi
                  sleep "$rerun_poll_sec"
                  wait_attempt=$((wait_attempt + 1))
                done
                continue
              else
                echo "Warning: failed to rerun wedged job ${wedged_id} on run ${run_id}." >&2
              fi
            else
              echo "Warning: run ${run_id} did not finish cancelling within timeout (status=${new_status:-unknown}); continuing to monitor." >&2
            fi
          else
            echo "Warning: failed to cancel run ${run_id} for wedged job ${wedged_id}." >&2
          fi
        fi
      fi
    fi

    sleep "$interval"
  done
}

wait_for_release() {
  local tag_name="$1"
  local gh_repo="$2"
  local attempt=1
  local max_attempts=$(( RELEASE_WAIT_MINUTES * 6 ))

  while [[ $attempt -le $max_attempts ]]; do
    if gh release view "$tag_name" --repo "$gh_repo" --json url >/dev/null 2>&1; then
      return 0
    fi
    echo "Waiting for release $tag_name on $gh_repo (attempt $attempt/$max_attempts)..."
    sleep 10
    attempt=$((attempt + 1))
  done

  return 1
}

expected_release_asset_names() {
  local version="$1"
  local asset_set="$2"

  case "$asset_set" in
    windows-x64)
      cat <<EOF
ShareX-Lite-${version}-setup-x64.exe
ShareX-Lite-${version}-portable-x64.zip
EOF
      ;;
    windows)
      cat <<EOF
ShareX-Lite-${version}-setup-x64.exe
ShareX-Lite-${version}-portable-x64.zip
ShareX-Lite-${version}-setup-arm64.exe
ShareX-Lite-${version}-portable-arm64.zip
EOF
      ;;
    macos)
      cat <<EOF
ShareX-Lite-${version}-macos-arm64.dmg
ShareX-Lite-${version}-macos-arm64.zip
EOF
      ;;
    linux)
      cat <<EOF
ShareX-Lite-${version}-linux-x64.tar.gz
ShareX-Lite-${version}-linux-x64.deb
ShareX-Lite-${version}-linux-x64.rpm
ShareX-Lite-${version}-linux-x64.AppImage
ShareX-Lite-${version}-linux-arm64.tar.gz
ShareX-Lite-${version}-linux-arm64.deb
ShareX-Lite-${version}-linux-arm64.rpm
ShareX-Lite-${version}-linux-arm64.AppImage
EOF
      ;;
    all)
      cat <<EOF
ShareX-Lite-${version}-setup-x64.exe
ShareX-Lite-${version}-portable-x64.zip
ShareX-Lite-${version}-setup-arm64.exe
ShareX-Lite-${version}-portable-arm64.zip
ShareX-Lite-${version}-macos-arm64.dmg
ShareX-Lite-${version}-macos-arm64.zip
ShareX-Lite-${version}-linux-x64.tar.gz
ShareX-Lite-${version}-linux-x64.deb
ShareX-Lite-${version}-linux-x64.rpm
ShareX-Lite-${version}-linux-x64.AppImage
ShareX-Lite-${version}-linux-arm64.tar.gz
ShareX-Lite-${version}-linux-arm64.deb
ShareX-Lite-${version}-linux-arm64.rpm
ShareX-Lite-${version}-linux-arm64.AppImage
EOF
      ;;
    *)
      echo "Error: invalid --assets set '$asset_set' (expected all, windows, windows-x64, linux, macos)." >&2
      exit 1
      ;;
  esac
}

required_release_asset_names() {
  local version="$1"

  expected_release_asset_names "$version" "$ASSET_SET"
}

verify_release_assets() {
  local tag_name="$1"
  local gh_repo="$2"
  local version="${tag_name#v}"
  local assets_json="" missing_list="" expected="" asset_count=0
  local attempt=1 max_attempts=36

  require_cmd jq
  if ! wait_for_release "$tag_name" "$gh_repo"; then
    echo "Error: release $tag_name was not found on $gh_repo." >&2
    exit 1
  fi

  while [[ $attempt -le $max_attempts ]]; do
    assets_json="$(gh release view "$tag_name" --repo "$gh_repo" --json assets)"
    asset_count="$(printf '%s' "$assets_json" | jq '.assets | length')"
    missing_list=""

    while IFS= read -r expected; do
      [[ -z "$expected" ]] && continue
      if ! printf '%s' "$assets_json" | jq -e --arg name "$expected" '.assets | any(.name == $name)' >/dev/null; then
        missing_list+="${expected}"$'\n'
      fi
    done < <(required_release_asset_names "$version")

    if [[ -z "$missing_list" ]]; then
      echo "Verified all expected release assets on $gh_repo for $tag_name (set=$ASSET_SET, count=$asset_count)."
      return 0
    fi

    echo "Waiting for release assets on $gh_repo/$tag_name (attempt $attempt/$max_attempts, found $asset_count)..."
    printf '%s' "$missing_list" | sed '/^$/d' | sed 's/^/  missing: /'
    sleep 10
    attempt=$((attempt + 1))
  done

  echo "Error: release $tag_name on $gh_repo is missing required ShareX assets:" >&2
  printf '%s' "$missing_list" | sed '/^$/d' | sed 's/^/  missing: /' >&2
  exit 1
}

ensure_release_body_and_title() {
  local tag_name="$1"
  local gh_repo="$2"
  local version="${tag_name#v}"
  local changelog_line="**Changelog:** https://github.com/${gh_repo}/blob/${tag_name}/CHANGELOG.md"
  local release_json="" existing_body="" checksum_rows="" body_file=""

  release_json="$(gh api "repos/${gh_repo}/releases/tags/${tag_name}")"
  existing_body="$(printf '%s' "$release_json" | jq -r '.body // ""')"

  if [[ "$existing_body" == *"**Changelog:**"* ]]; then
    gh release edit "$tag_name" --repo "$gh_repo" --title "ShareX-Lite ${version}" >/dev/null
    echo "Release title & changelog link already present on $tag_name."
    return 0
  fi

  body_file="$(mktemp)"
  {
    printf '%s\n' "$changelog_line"
    if [[ -n "$existing_body" ]]; then
      printf '\n%s\n' "$existing_body"
    else
      if printf '%s' "$release_json" | jq -e '.assets | any(.name | test("-macos-"))' >/dev/null 2>&1; then
        printf '\n> **macOS note:** macOS builds are ad-hoc signed (not Apple Developer signed or notarized). On first launch, right-click the app and choose **Open** (or allow it in **System Settings > Privacy & Security**).\n'
      fi
      checksum_rows="$(printf '%s' "$release_json" | jq -r '.assets | sort_by(.name)[] | "| \(.name) | `\((.digest // "pending") | sub("^sha256:"; ""))` |"')"
      if [[ -n "$checksum_rows" ]]; then
        printf '\n| File | SHA256 |\n| --- | --- |\n%s\n' "$checksum_rows"
      fi
    fi
  } > "$body_file"

  gh release edit "$tag_name" --repo "$gh_repo" --title "ShareX-Lite ${version}" --notes-file "$body_file" >/dev/null
  rm -f "$body_file"
  echo "Updated release title ('ShareX-Lite ${version}') and changelog link on $tag_name."
}

# The channel policy of a repository: a repository that publishes its stable tags as stable releases says so
# here, and every other repository publishes them as pre-releases.
default_prerelease_for_repo() {
  case "$1" in
    fiscava/ShareX-Lite) echo 0 ;;
    ShareX/ShareX) echo 0 ;;
    ShareX/ShareX-Rust) echo 0 ;;
    *) echo 1 ;;
  esac
}

# Whether a tag names a pre-release: v1.2.3-rc1, v1.2.3-alpha2 and v1.2.3-beta1 are pre-releases, and v1.2.3 is a
# stable release. A tag that names a pre-release is a pre-release on every repository, whatever the policy of the
# repository is.
tag_is_prerelease() {
  [[ "$1" =~ ^v[0-9]+\.[0-9]+\.[0-9]+-[0-9A-Za-z.-]+$ ]]
}

# The channel of a release: what the caller asked for, else the channel the tag names, else the policy of the
# repository.
resolve_channel() {
  local tag_name="$1"
  if [[ -n "$SET_PRERELEASE" ]]; then
    echo "$SET_PRERELEASE"
    return 0
  fi
  if tag_is_prerelease "$tag_name"; then
    echo 1
    return 0
  fi
  echo "$REPO_PRERELEASE"
}

apply_release_channel() {
  local tag_name="$1"
  local gh_repo="$2"
  local as_prerelease="$3"
  local draft_flag="--draft=false"
  local is_prerelease="" release_url=""

  if [[ $KEEP_DRAFT -eq 1 ]]; then
    draft_flag="--draft=true"
  fi

  if [[ "$as_prerelease" -eq 1 ]]; then
    echo "Applying channel policy: pre-release (draft=$KEEP_DRAFT) on $gh_repo..."
    gh release edit "$tag_name" --repo "$gh_repo" "$draft_flag" --prerelease --latest=false >/dev/null
    is_prerelease="$(gh release view "$tag_name" --repo "$gh_repo" --json isPrerelease --jq '.isPrerelease')"
    [[ "$is_prerelease" == "true" ]] || { echo "Error: release $tag_name was not marked pre-release." >&2; exit 1; }
  else
    echo "Applying channel policy: stable/latest (draft=$KEEP_DRAFT) on $gh_repo..."
    gh release edit "$tag_name" --repo "$gh_repo" "$draft_flag" --prerelease=false --latest >/dev/null
    is_prerelease="$(gh release view "$tag_name" --repo "$gh_repo" --json isPrerelease --jq '.isPrerelease')"
    [[ "$is_prerelease" == "false" ]] || { echo "Error: release $tag_name is still marked pre-release." >&2; exit 1; }
    if [[ $KEEP_DRAFT -eq 0 ]]; then
      if [[ "$(gh api "repos/${gh_repo}/releases/latest" --jq '.tag_name')" != "$tag_name" ]]; then
        echo "Error: release $tag_name was not marked latest." >&2
        exit 1
      fi
    fi
  fi

  release_url="$(gh release view "$tag_name" --repo "$gh_repo" --json url --jq '.url')"
  echo "Release ready: $release_url"
}

publish_changelog_repo() {
  local version="$1"
  local changelog_dir="" changelog_file=""

  if [[ $SKIP_CHANGELOG -eq 1 || $NO_CHANGELOG_PUSH -eq 1 ]]; then
    echo "Step 7b skipped: changelog repo commit/push disabled."
    return 0
  fi

  changelog_dir="$(cd "$(dirname "$CHANGELOG_PATH")" && pwd -P)"
  changelog_file="$(basename "$CHANGELOG_PATH")"

  if [[ "$changelog_dir" == "$repo_root" ]]; then
    echo "Step 7b: $CHANGELOG_PATH lives in this repository and was already committed/pushed."
    return 0
  fi

  if ! git -C "$changelog_dir" rev-parse --is-inside-work-tree >/dev/null 2>&1; then
    echo "Warning: $changelog_dir is not a git repo; skipping changelog push." >&2
    return 0
  fi

  if [[ -z "$(git -C "$changelog_dir" status --porcelain -- "$changelog_file")" ]]; then
    echo "Step 7b: $CHANGELOG_PATH has no uncommitted changes to commit."
    return 0
  fi

  git -C "$changelog_dir" add -- "$changelog_file"
  git -C "$changelog_dir" commit -m "docs(changelog): add ShareX-Lite ${version}"
  git -C "$changelog_dir" push origin HEAD
  echo "Published changelog commit to $changelog_dir."
}

SKIP_MAINTENANCE=0
AUTO_COMMIT=0
ASSUME_CHANGELOG_DONE=0
SKIP_CHANGELOG=0
CHANGELOG_PATH="CHANGELOG.md"
NO_CHANGELOG_PUSH=0
EXPECTED_SHA=""
SKIP_STORAGE_CHECK=0
STORAGE_ORG="ShareX"
STORAGE_LIMIT_MB=450
SKIP_PRECHECK=0
MONITOR=0
MONITOR_INTERVAL=120
MACOS_RETRY_BACKOFF=60
MAX_MACOS_RETRIES=0
WEDGED_TIMEOUT_MIN=10
MAX_WEDGED_RERUNS=2
RELEASE_WAIT_MINUTES=30
WORKFLOW_NAME="Release"
ASSET_SET="all"
GH_TARGET_REPO=""
PUSH_REMOTE="origin"
TARGET_BRANCH="main"
SET_PRERELEASE=""
KEEP_DRAFT=0

PASSTHROUGH_ARGS=()
if [[ "${BASH_SOURCE[0]}" != "$0" ]]; then
  return 0
fi

while [[ $# -gt 0 ]]; do
  case "$1" in
    --skip-maintenance)
      SKIP_MAINTENANCE=1
      shift
      ;;
    --auto-commit)
      AUTO_COMMIT=1
      shift
      ;;
    --assume-changelog-done)
      ASSUME_CHANGELOG_DONE=1
      shift
      ;;
    --skip-changelog)
      SKIP_CHANGELOG=1
      shift
      ;;
    --changelog-path)
      [[ $# -ge 2 ]] || { echo "Error: --changelog-path requires a path." >&2; exit 1; }
      CHANGELOG_PATH="$2"
      shift 2
      ;;
    --no-changelog-push)
      NO_CHANGELOG_PUSH=1
      shift
      ;;
    --expected-sha)
      [[ $# -ge 2 && "$2" =~ ^[0-9a-f]{40}$ ]] || { echo "Error: --expected-sha requires a lowercase 40-hex commit SHA." >&2; exit 1; }
      EXPECTED_SHA="$2"
      shift 2
      ;;
    --skip-storage-check)
      SKIP_STORAGE_CHECK=1
      shift
      ;;
    --storage-org)
      [[ $# -ge 2 ]] || { echo "Error: --storage-org requires an organization name." >&2; exit 1; }
      STORAGE_ORG="$2"
      shift 2
      ;;
    --storage-limit-mb)
      [[ $# -ge 2 && "$2" =~ ^[1-9][0-9]*$ ]] || { echo "Error: --storage-limit-mb requires a positive integer." >&2; exit 1; }
      STORAGE_LIMIT_MB="$2"
      shift 2
      ;;
    --skip-precheck)
      SKIP_PRECHECK=1
      shift
      ;;
    --monitor)
      MONITOR=1
      shift
      ;;
    --monitor-interval)
      [[ $# -ge 2 ]] || { echo "Error: --monitor-interval requires seconds." >&2; exit 1; }
      MONITOR_INTERVAL="$2"
      shift 2
      ;;
    --macos-retry-backoff)
      [[ $# -ge 2 && "$2" =~ ^[1-9][0-9]*$ ]] || { echo "Error: --macos-retry-backoff requires positive seconds." >&2; exit 1; }
      MACOS_RETRY_BACKOFF="$2"
      shift 2
      ;;
    --max-macos-retries)
      [[ $# -ge 2 && "$2" =~ ^[0-9]+$ ]] || { echo "Error: --max-macos-retries requires a non-negative integer." >&2; exit 1; }
      MAX_MACOS_RETRIES="$2"
      shift 2
      ;;
    --wedged-timeout-min)
      [[ $# -ge 2 && "$2" =~ ^[1-9][0-9]*$ ]] || { echo "Error: --wedged-timeout-min requires positive minutes." >&2; exit 1; }
      WEDGED_TIMEOUT_MIN="$2"
      shift 2
      ;;
    --max-wedged-reruns)
      [[ $# -ge 2 && "$2" =~ ^[0-9]+$ ]] || { echo "Error: --max-wedged-reruns requires a non-negative integer." >&2; exit 1; }
      MAX_WEDGED_RERUNS="$2"
      shift 2
      ;;
    --release-wait)
      [[ $# -ge 2 && "$2" =~ ^[1-9][0-9]*$ ]] || { echo "Error: --release-wait requires positive minutes." >&2; exit 1; }
      RELEASE_WAIT_MINUTES="$2"
      shift 2
      ;;
    --workflow)
      [[ $# -ge 2 ]] || { echo "Error: --workflow requires a workflow name or file." >&2; exit 1; }
      WORKFLOW_NAME="$2"
      shift 2
      ;;
    --assets)
      [[ $# -ge 2 ]] || { echo "Error: --assets requires a set name." >&2; exit 1; }
      ASSET_SET="$2"
      shift 2
      ;;
    --repo)
      [[ $# -ge 2 ]] || { echo "Error: --repo requires owner/name." >&2; exit 1; }
      GH_TARGET_REPO="$2"
      shift 2
      ;;
    --push-remote)
      [[ $# -ge 2 ]] || { echo "Error: --push-remote requires a remote name." >&2; exit 1; }
      PUSH_REMOTE="$2"
      PASSTHROUGH_ARGS+=("--push-remote" "$2")
      shift 2
      ;;
    --branch)
      [[ $# -ge 2 ]] || { echo "Error: --branch requires a branch name." >&2; exit 1; }
      TARGET_BRANCH="$2"
      PASSTHROUGH_ARGS+=("--branch" "$2")
      shift 2
      ;;
    --set-prerelease)
      SET_PRERELEASE=1
      shift
      ;;
    --no-prerelease)
      SET_PRERELEASE=0
      shift
      ;;
    --keep-draft)
      KEEP_DRAFT=1
      shift
      ;;
    -h|--help)
      usage
      exit 0
      ;;
    --)
      shift
      PASSTHROUGH_ARGS+=("$@")
      break
      ;;
    *)
      PASSTHROUGH_ARGS+=("$1")
      shift
      ;;
  esac
done

[[ "$MONITOR_INTERVAL" =~ ^[1-9][0-9]*$ ]] || { echo "Error: --monitor-interval must be positive." >&2; exit 1; }
expected_release_asset_names "0.0.0" "$ASSET_SET" >/dev/null

require_cmd git
require_cmd cargo
require_cmd python3

repo_root="$(git rev-parse --show-toplevel 2>/dev/null || true)"
[[ -n "$repo_root" ]] || { echo "Error: not inside a git repository." >&2; exit 1; }
cd "$repo_root"
repo_root="$(pwd -P)"

if ! GH_TARGET_REPO="$(resolve_github_repo_prefer_origin "$GH_TARGET_REPO")"; then
  echo "Error: could not resolve GitHub repo from origin. Pass --repo owner/name." >&2
  exit 1
fi
# The channel of the release is settled once the tag is known: a tag that names a pre-release is a pre-release,
# and a stable tag follows the policy of the repository.
REPO_PRERELEASE="$(default_prerelease_for_repo "$GH_TARGET_REPO")"

CHANGELOG_SKILL="$repo_root/.agents/skills/sharex-changelog/SKILL.md"
BUMP_SCRIPT="$repo_root/.agents/skills/publish-release/scripts/bump-version-commit-tag.sh"
[[ -f "$CHANGELOG_SKILL" ]] || { echo "Error: missing changelog skill: $CHANGELOG_SKILL" >&2; exit 1; }
[[ -x "$BUMP_SCRIPT" ]] || { echo "Error: missing or non-executable bump script: $BUMP_SCRIPT" >&2; exit 1; }

echo "GitHub repo target: $GH_TARGET_REPO"
echo "Release branch    : $TARGET_BRANCH (remote: $PUSH_REMOTE)"
echo "Release channel   : $([[ "$REPO_PRERELEASE" -eq 1 ]] && echo "pre-release" || echo "stable (latest)") for a stable tag (a -rc, -alpha or -beta tag is a pre-release)"
echo "Asset verification: $ASSET_SET"

if ! passthrough_has_flag "--branch"; then
  PASSTHROUGH_ARGS+=("--branch" "$TARGET_BRANCH")
fi

if [[ $SKIP_MAINTENANCE -eq 0 ]]; then
  run_maintenance_step
else
  echo "Step 1 skipped by request (--skip-maintenance)."
fi

RELEASE_TARGET_VERSION=""
resolve_release_target_version
run_changelog_step "$RELEASE_TARGET_VERSION"
lock_target_commit_sha
run_storage_check_step
run_precheck_step
verify_locked_commit_sha
warn_manual_gates_upfront

echo "Step 3: bumping version, committing, and tagging..."
bash "$BUMP_SCRIPT" "${PASSTHROUGH_ARGS[@]}"

if passthrough_has_flag "--dry-run"; then
  echo "[dry-run] Would monitor workflow '$WORKFLOW_NAME', verify '$ASSET_SET' ShareX-Lite assets, set channel policy, and publish $CHANGELOG_PATH."
  exit 0
fi

if passthrough_has_flag "--no-tag" || passthrough_has_flag "--no-push"; then
  echo "Done: bump step completed without remote tag push."
  exit 0
fi

require_cmd gh
require_cmd jq
new_version="$(read_workspace_version "Cargo.toml")"
tag_name="v${new_version}"

SET_PRERELEASE="$(resolve_channel "$tag_name")"
echo "Release channel   : $([[ "$SET_PRERELEASE" -eq 1 ]] && echo "pre-release" || echo "stable (latest)") for $tag_name"

if [[ $MONITOR -eq 1 ]]; then
  echo "Step 4: monitoring workflow '$WORKFLOW_NAME' for tag $tag_name every ${MONITOR_INTERVAL}s..."
  run_id="$(find_tag_run_id "$WORKFLOW_NAME" "$tag_name" "$GH_TARGET_REPO" || true)"
  [[ -n "$run_id" ]] || { echo "Error: could not find workflow run for tag $tag_name." >&2; exit 1; }
  echo "Found workflow run: $run_id"
  if ! monitor_release_run "$run_id" "$MONITOR_INTERVAL" "$GH_TARGET_REPO" "$MACOS_RETRY_BACKOFF" "$MAX_MACOS_RETRIES"; then
    echo "Release workflow failed. Fix the root cause, commit/push, and retry with the next patch version." >&2
    exit 1
  fi
fi

echo "Step 5: verifying ShareX-Lite release assets and the release body for $tag_name..."
verify_release_assets "$tag_name" "$GH_TARGET_REPO"
ensure_release_body_and_title "$tag_name" "$GH_TARGET_REPO"

echo "Step 6: applying release channel policy and publishing changelog..."
apply_release_channel "$tag_name" "$GH_TARGET_REPO" "$SET_PRERELEASE"
publish_changelog_repo "$new_version"

echo "Release sequence completed for ShareX-Lite $new_version ($tag_name) on $GH_TARGET_REPO."
