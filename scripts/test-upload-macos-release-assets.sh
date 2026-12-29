#!/usr/bin/env bash
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
TARGET_SCRIPT="$SCRIPT_DIR/upload-macos-release-assets.sh"

TMP_ROOT="$(mktemp -d)"
trap 'rm -rf "$TMP_ROOT"' EXIT

TEST_VERSION="0.4.0"
TEST_TAG="v${TEST_VERSION}"
TEST_RUN_ID="52408049741"
TEST_SHA="82f546e9a99ac0d73c2e50af4207f7b297eaf635"
TEST_REPO="fiscava/ShareX-Lite"
TEST_PRIVATE_REPO="ShareX/macos-builder"
TEST_STAGING_TAG="staging-sharex-lite-${TEST_VERSION}-run-${TEST_RUN_ID}"
TEST_DMG="ShareX-Lite-${TEST_VERSION}-macos-arm64.dmg"
TEST_ZIP="ShareX-Lite-${TEST_VERSION}-macos-arm64.zip"
LINUX_ASSET="ShareX-Lite-${TEST_VERSION}-linux-x64.tar.gz"
LINUX_HASH="0123456789ABCDEF0123456789ABCDEF0123456789ABCDEF0123456789ABCDEF"

BIN_DIR="$TMP_ROOT/bin"
FIXTURE_DIR="$TMP_ROOT/fixtures"
mkdir -p "$BIN_DIR" "$FIXTURE_DIR"

make_fixtures() {
  local dir="$1"
  local sha_override="${2:-}"
  local add_extra="${3:-0}"
  rm -rf "$dir"
  mkdir -p "$dir"
  printf 'fake-dmg-content-%s\n' "$TEST_VERSION" > "$dir/$TEST_DMG"
  printf 'fake-zip-content-%s\n' "$TEST_VERSION" > "$dir/$TEST_ZIP"

  python3 - "$dir" "$TEST_REPO" "$TEST_VERSION" "$TEST_SHA" "$TEST_RUN_ID" "$TEST_DMG" "$TEST_ZIP" "$sha_override" <<'PY'
import hashlib, json, sys
from pathlib import Path

d = Path(sys.argv[1])
repo, ver, sha, run_id, dmg, zf, sha_override = sys.argv[2:]
dmg_h = hashlib.sha256((d / dmg).read_bytes()).hexdigest().upper()
zip_h = hashlib.sha256((d / zf).read_bytes()).hexdigest().upper()
sum_dmg_h = sha_override if sha_override else dmg_h

(d / "SHA256SUMS.txt").write_text(f"{sum_dmg_h}  {dmg}\n{zip_h}  {zf}\n", encoding="utf-8")
meta = {
    "repo": repo,
    "commit_sha": sha,
    "version": ver,
    "arch": "arm64",
    "target": "aarch64-apple-darwin",
    "profile": "release-fast",
    "is_release": True,
    "signed": "adhoc",
    "notarized": False,
    "runner": "meepbook-macos",
    "run_id": run_id,
    "run_url": f"https://github.com/ShareX/macos-builder/actions/runs/{run_id}",
    "files": {dmg: dmg_h, zf: zip_h},
}
(d / "metadata.json").write_text(json.dumps(meta, indent=2) + "\n", encoding="utf-8")
PY

  if [[ "$add_extra" == "1" ]]; then
    printf 'unexpected\n' > "$dir/extra.txt"
  fi
}

cat > "$BIN_DIR/gh" <<'SHIM'
#!/usr/bin/env bash
set -euo pipefail

printf '%s\n' "$*" >> "$MOCK_GH_LOG"

if [[ "$1" == "run" && "$2" == "download" ]]; then
  echo "ERROR: gh run download must not be called" >&2
  exit 99
fi

if [[ "$1" == "release" && "$2" == "view" ]]; then
  tag="$3"
  repo=""
  shift 3
  while [[ $# -gt 0 ]]; do
    case "$1" in
      --repo) repo="$2"; shift 2 ;;
      *) shift ;;
    esac
  done
  if [[ "$repo" == "$MOCK_PRIVATE_REPO" ]]; then
    if [[ "${MOCK_STAGING_MISSING:-0}" == "1" ]]; then
      echo "release not found" >&2
      exit 1
    fi
    is_draft="${MOCK_STAGING_IS_DRAFT:-true}"
    python3 - "$is_draft" "$MOCK_FIXTURE_DIR" <<'PY'
import json, sys
from pathlib import Path
is_draft = sys.argv[1].lower() == "true"
d = Path(sys.argv[2])
assets = [{"name": p.name, "size": p.stat().st_size} for p in sorted(d.iterdir())]
print(json.dumps({"isDraft": is_draft, "assets": assets}))
PY
    exit 0
  fi
  if [[ "$repo" == "$MOCK_PUBLIC_REPO" ]]; then
    cat "$MOCK_STATE_DIR/public_release.json"
    exit 0
  fi
fi

if [[ "$1" == "api" ]]; then
  endpoint="$2"
  if [[ "$endpoint" == "repos/${MOCK_PUBLIC_REPO}/git/ref/tags/${MOCK_TAG}" ]]; then
    printf '{"object":{"type":"commit","sha":"%s"}}\n' "$MOCK_SHA"
    exit 0
  fi
  if [[ "$endpoint" == "repos/${MOCK_PUBLIC_REPO}/compare/main...${MOCK_SHA}" ]]; then
    printf 'identical\n'
    exit 0
  fi
fi

if [[ "$1" == "run" && "$2" == "view" ]]; then
  status="${MOCK_RUN_STATUS:-completed}"
  conclusion="${MOCK_RUN_CONCLUSION:-success}"
  event="${MOCK_RUN_EVENT:-workflow_dispatch}"
  workflow="${MOCK_RUN_WORKFLOW:-ShareX-Lite macOS CI}"
  printf '{"status":"%s","conclusion":"%s","event":"%s","workflowName":"%s","url":"https://example.invalid/run"}\n' \
    "$status" "$conclusion" "$event" "$workflow"
  exit 0
fi

if [[ "$1" == "release" && "$2" == "download" ]]; then
  dir=""
  shift 3
  while [[ $# -gt 0 ]]; do
    case "$1" in
      --dir) dir="$2"; shift 2 ;;
      *) shift ;;
    esac
  done
  cp "$MOCK_FIXTURE_DIR/"* "$dir/"
  exit 0
fi

if [[ "$1" == "release" && "$2" == "upload" ]]; then
  shift 3
  files=()
  while [[ $# -gt 0 ]]; do
    case "$1" in
      --repo) shift 2 ;;
      --clobber) shift ;;
      *) files+=("$1"); shift ;;
    esac
  done
  python3 - "$MOCK_STATE_DIR/public_release.json" "${files[@]}" <<'PY'
import hashlib, json, sys
from pathlib import Path
state_path = Path(sys.argv[1])
state = json.loads(state_path.read_text(encoding="utf-8"))
by_name = {a["name"]: a for a in state["assets"]}
for f in sys.argv[2:]:
    p = Path(f)
    h = hashlib.sha256(p.read_bytes()).hexdigest()
    by_name[p.name] = {"name": p.name, "digest": f"sha256:{h}"}
state["assets"] = [by_name[k] for k in sorted(by_name)]
state_path.write_text(json.dumps(state), encoding="utf-8")
PY
  exit 0
fi

if [[ "$1" == "release" && "$2" == "edit" ]]; then
  notes_file=""
  shift 3
  while [[ $# -gt 0 ]]; do
    case "$1" in
      --notes-file) notes_file="$2"; shift 2 ;;
      --repo|--title) shift 2 ;;
      *) shift ;;
    esac
  done
  python3 - "$MOCK_STATE_DIR/public_release.json" "$notes_file" <<'PY'
import json, sys
from pathlib import Path
state_path = Path(sys.argv[1])
state = json.loads(state_path.read_text(encoding="utf-8"))
state["body"] = Path(sys.argv[2]).read_text(encoding="utf-8")
state_path.write_text(json.dumps(state), encoding="utf-8")
PY
  exit 0
fi

echo "ERROR: unhandled mock gh call: $*" >&2
exit 98
SHIM
chmod +x "$BIN_DIR/gh"

run_case() {
  local name="$1"
  local state_dir="$TMP_ROOT/state-${name}"
  mkdir -p "$state_dir"
  : > "$state_dir/gh.log"
  cat > "$state_dir/public_release.json" <<JSON
{"isDraft":true,"url":"https://github.com/${TEST_REPO}/releases/tag/${TEST_TAG}","name":"ShareX-Lite ${TEST_VERSION}","body":"","assets":[{"name":"${LINUX_ASSET}","digest":"sha256:${LINUX_HASH}"}]}
JSON
  LAST_STATE_DIR="$state_dir"
  LAST_GH_LOG="$state_dir/gh.log"
}

pass_count=0
assert_ok() {
  local label="$1"
  shift
  if ! output="$("$@" 2>&1)"; then
    echo "FAIL [$label]: expected exit 0, got failure:" >&2
    echo "$output" >&2
    exit 1
  fi
  LAST_OUTPUT="$output"
  pass_count=$((pass_count + 1))
  echo "PASS [$label]"
}

assert_fail() {
  local label="$1"
  local expect="$2"
  shift 2
  if output="$("$@" 2>&1)"; then
    echo "FAIL [$label]: expected failure containing '$expect', got exit 0:" >&2
    echo "$output" >&2
    exit 1
  fi
  if [[ "$output" != *"$expect"* ]]; then
    echo "FAIL [$label]: expected message containing '$expect', got:" >&2
    echo "$output" >&2
    exit 1
  fi
  pass_count=$((pass_count + 1))
  echo "PASS [$label]"
}

base_env=(
  "PATH=$BIN_DIR:$PATH"
  "MOCK_PUBLIC_REPO=$TEST_REPO"
  "MOCK_PRIVATE_REPO=$TEST_PRIVATE_REPO"
  "MOCK_TAG=$TEST_TAG"
  "MOCK_SHA=$TEST_SHA"
  "MOCK_FIXTURE_DIR=$FIXTURE_DIR"
)

# 1. Default --private-repo is ShareX/macos-builder
assert_ok "help-default-private-repo" "$TARGET_SCRIPT" --help
grep -q "default: ShareX/macos-builder" <<<"$LAST_OUTPUT" || {
  echo "FAIL [help-default-private-repo]: missing default ShareX/macos-builder" >&2
  exit 1
}

# 2. Happy path: --run-id --dry-run uses staging release view + download (never gh run download)
make_fixtures "$FIXTURE_DIR"
run_case "dry-run-ok"
assert_ok "dry-run-ok" env "${base_env[@]}" "MOCK_STATE_DIR=$LAST_STATE_DIR" "MOCK_GH_LOG=$LAST_GH_LOG" \
  "$TARGET_SCRIPT" --tag "$TEST_TAG" --run-id "$TEST_RUN_ID" --dry-run
grep -q "^release view ${TEST_STAGING_TAG} --repo ${TEST_PRIVATE_REPO} --json isDraft,assets$" "$LAST_GH_LOG"
grep -q "^release download ${TEST_STAGING_TAG} --repo ${TEST_PRIVATE_REPO} --dir " "$LAST_GH_LOG"
if grep -q "^run download " "$LAST_GH_LOG"; then
  echo "FAIL [dry-run-ok]: gh run download was called" >&2
  exit 1
fi
grep -q "^\[dry-run\] Would upload ${TEST_DMG} and ${TEST_ZIP}" <<<"$LAST_OUTPUT"

# 3. Happy path: full upload and SHA256 release body rebuild
run_case "upload-ok"
assert_ok "upload-ok" env "${base_env[@]}" "MOCK_STATE_DIR=$LAST_STATE_DIR" "MOCK_GH_LOG=$LAST_GH_LOG" \
  "$TARGET_SCRIPT" --tag "$TEST_TAG" --run-id "$TEST_RUN_ID"
grep -q "^release upload ${TEST_TAG} --repo ${TEST_REPO} --clobber " "$LAST_GH_LOG"
grep -q "^release edit ${TEST_TAG} --repo ${TEST_REPO} --title ShareX-Lite ${TEST_VERSION}" "$LAST_GH_LOG"
if grep -q "^run download " "$LAST_GH_LOG"; then
  echo "FAIL [upload-ok]: gh run download was called" >&2
  exit 1
fi
python3 - "$LAST_STATE_DIR/public_release.json" "$LINUX_ASSET" "$LINUX_HASH" "$TEST_DMG" "$TEST_ZIP" <<'PY'
import json, sys
state = json.loads(open(sys.argv[1], encoding="utf-8").read())
linux_name, linux_hash, dmg, zf = sys.argv[2:]
names = [a["name"] for a in state["assets"]]
assert set(names) == {linux_name, dmg, zf}, f"unexpected assets: {names}"
body = state["body"]
assert f"| {linux_name} | `{linux_hash}` |" in body, body
assert f"| {dmg} | `" in body and f"| {zf} | `" in body, body
rows = [line for line in body.splitlines() if line.startswith("| ShareX-Lite-")]
assert rows == sorted(rows), f"table rows not sorted: {rows}"
PY

# 4. Non-green run rejected
run_case "non-green-run"
assert_fail "non-green-run" "is not green" \
  env "${base_env[@]}" "MOCK_STATE_DIR=$LAST_STATE_DIR" "MOCK_GH_LOG=$LAST_GH_LOG" \
  "MOCK_RUN_CONCLUSION=failure" \
  "$TARGET_SCRIPT" --tag "$TEST_TAG" --run-id "$TEST_RUN_ID" --dry-run

# 5. Wrong workflow rejected
run_case "wrong-workflow"
assert_fail "wrong-workflow" "workflow mismatch" \
  env "${base_env[@]}" "MOCK_STATE_DIR=$LAST_STATE_DIR" "MOCK_GH_LOG=$LAST_GH_LOG" \
  "MOCK_RUN_WORKFLOW=Other CI" \
  "$TARGET_SCRIPT" --tag "$TEST_TAG" --run-id "$TEST_RUN_ID" --dry-run

# 6. Missing staging release rejected
run_case "missing-staging"
assert_fail "missing-staging" "release not found" \
  env "${base_env[@]}" "MOCK_STATE_DIR=$LAST_STATE_DIR" "MOCK_GH_LOG=$LAST_GH_LOG" \
  "MOCK_STAGING_MISSING=1" \
  "$TARGET_SCRIPT" --tag "$TEST_TAG" --run-id "$TEST_RUN_ID" --dry-run

# 7. Non-draft staging release rejected
run_case "non-draft-staging"
assert_fail "non-draft-staging" "must be a draft" \
  env "${base_env[@]}" "MOCK_STATE_DIR=$LAST_STATE_DIR" "MOCK_GH_LOG=$LAST_GH_LOG" \
  "MOCK_STAGING_IS_DRAFT=false" \
  "$TARGET_SCRIPT" --tag "$TEST_TAG" --run-id "$TEST_RUN_ID" --dry-run

# 8. SHA256 mismatch rejected
make_fixtures "$FIXTURE_DIR" "FFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFF"
run_case "sha-mismatch"
assert_fail "sha-mismatch" "SHA256 mismatch vs SHA256SUMS.txt" \
  env "${base_env[@]}" "MOCK_STATE_DIR=$LAST_STATE_DIR" "MOCK_GH_LOG=$LAST_GH_LOG" \
  "$TARGET_SCRIPT" --tag "$TEST_TAG" --run-id "$TEST_RUN_ID" --dry-run

# 9. Extra unexpected asset rejected
make_fixtures "$FIXTURE_DIR" "" 1
run_case "extra-asset"
assert_fail "extra-asset" "artifact directory entries mismatch" \
  env "${base_env[@]}" "MOCK_STATE_DIR=$LAST_STATE_DIR" "MOCK_GH_LOG=$LAST_GH_LOG" \
  "$TARGET_SCRIPT" --tag "$TEST_TAG" --run-id "$TEST_RUN_ID" --dry-run

echo "ALL ${pass_count} MOCK TESTS PASSED"
