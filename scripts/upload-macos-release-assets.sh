#!/usr/bin/env bash
set -euo pipefail

usage() {
  cat <<'USAGE'
Usage: upload-macos-release-assets.sh --tag vX.Y.Z (--run-id ID | --artifact-dir DIR) [options]

Trusted operator transfer script: downloads macOS ARM64 packages from the draft
staging release (`staging-sharex-lite-<version>-run-<id>`) created by a completed
manual dispatch run in private `ShareX/macos-builder` (no tokens exposed to
public workflows), verifies exact commit SHA + SHA256 checksums, uploads only the
.dmg and .zip to the draft GitHub Release on `fiscava/ShareX-Lite`, and rebuilds
the release's sorted `| File | SHA256 |` table across all assets.

Options:
  --tag <vX.Y.Z>              Release tag on the public repo (required)
  --repo <owner/name>         Public repo (default: fiscava/ShareX-Lite)
  --private-repo <owner/name> Private companion CI repo (default: ShareX/macos-builder)
  --run-id <id>               Completed workflow_dispatch run ID (downloads draft staging release)
  --artifact-dir <dir>        Use an already-downloaded artifact directory (offline verification)
  --expected-sha <40-hex>     Required commit SHA when using --artifact-dir offline with --dry-run
  --dry-run                   Validate everything without uploading or editing the release
  --allow-published           Permit updating a non-draft release (refused by default)
  -h, --help                  Show this help
USAGE
}

TAG=""
REPO="fiscava/ShareX-Lite"
PRIVATE_REPO="ShareX/macos-builder"
RUN_ID=""
ARTIFACT_DIR=""
EXPECTED_SHA=""
DRY_RUN=0
ALLOW_PUBLISHED=0

while [[ $# -gt 0 ]]; do
  case "$1" in
    --tag)
      [[ $# -ge 2 ]] || { echo "Error: --tag requires a value." >&2; exit 2; }
      TAG="$2"
      shift 2
      ;;
    --repo)
      [[ $# -ge 2 ]] || { echo "Error: --repo requires owner/name." >&2; exit 2; }
      REPO="$2"
      shift 2
      ;;
    --private-repo)
      [[ $# -ge 2 ]] || { echo "Error: --private-repo requires owner/name." >&2; exit 2; }
      PRIVATE_REPO="$2"
      shift 2
      ;;
    --run-id)
      [[ $# -ge 2 ]] || { echo "Error: --run-id requires a numeric ID." >&2; exit 2; }
      RUN_ID="$2"
      shift 2
      ;;
    --artifact-dir)
      [[ $# -ge 2 ]] || { echo "Error: --artifact-dir requires a directory path." >&2; exit 2; }
      ARTIFACT_DIR="$2"
      shift 2
      ;;
    --expected-sha)
      [[ $# -ge 2 ]] || { echo "Error: --expected-sha requires a 40-hex SHA." >&2; exit 2; }
      EXPECTED_SHA="$2"
      shift 2
      ;;
    --dry-run)
      DRY_RUN=1
      shift
      ;;
    --allow-published)
      ALLOW_PUBLISHED=1
      shift
      ;;
    -h|--help)
      usage
      exit 0
      ;;
    *)
      echo "Error: unknown argument '$1'." >&2
      usage >&2
      exit 2
      ;;
  esac
done

if [[ ! "$TAG" =~ ^v[0-9]+\.[0-9]+\.[0-9]+(-[0-9A-Za-z.-]+)?$ ]]; then
  echo "Error: --tag must match vX.Y.Z or vX.Y.Z-prerelease (got: '$TAG')." >&2
  exit 2
fi
if [[ ! "$REPO" =~ ^[A-Za-z0-9._-]+/[A-Za-z0-9._-]+$ ]]; then
  echo "Error: invalid --repo '$REPO'." >&2
  exit 2
fi
if [[ ! "$PRIVATE_REPO" =~ ^[A-Za-z0-9._-]+/[A-Za-z0-9._-]+$ ]]; then
  echo "Error: invalid --private-repo '$PRIVATE_REPO'." >&2
  exit 2
fi
if [[ -n "$RUN_ID" && -n "$ARTIFACT_DIR" ]] || [[ -z "$RUN_ID" && -z "$ARTIFACT_DIR" ]]; then
  echo "Error: pass exactly one of --run-id or --artifact-dir." >&2
  exit 2
fi
if [[ -n "$RUN_ID" && ! "$RUN_ID" =~ ^[0-9]+$ ]]; then
  echo "Error: --run-id must be numeric (got: '$RUN_ID')." >&2
  exit 2
fi
if [[ -n "$EXPECTED_SHA" && ! "$EXPECTED_SHA" =~ ^[0-9a-f]{40}$ ]]; then
  echo "Error: --expected-sha must be a lowercase 40-hex commit SHA." >&2
  exit 2
fi

for cmd in python3; do
  command -v "$cmd" >/dev/null 2>&1 || { echo "Error: required command not found: $cmd" >&2; exit 1; }
done
if [[ $DRY_RUN -eq 0 || -n "$RUN_ID" ]]; then
  for cmd in gh jq; do
    command -v "$cmd" >/dev/null 2>&1 || { echo "Error: required command not found: $cmd" >&2; exit 1; }
  done
fi

VERSION="${TAG#v}"
ARTIFACT_NAME="ShareX-Lite-${VERSION}-macos-arm64"
DMG_NAME="${ARTIFACT_NAME}.dmg"
ZIP_NAME="${ARTIFACT_NAME}.zip"

tmp_dir="$(mktemp -d)"
trap 'rm -rf "$tmp_dir"' EXIT

TAG_COMMIT_SHA="$EXPECTED_SHA"
if [[ $DRY_RUN -eq 0 || -n "$RUN_ID" ]]; then
  release_json="$(gh release view "$TAG" --repo "$REPO" --json isDraft,url,name,assets)"
  is_draft="$(printf '%s' "$release_json" | jq -r '.isDraft')"
  if [[ "$is_draft" != "true" && $ALLOW_PUBLISHED -eq 0 ]]; then
    echo "Error: release '$TAG' on '$REPO' is already published (isDraft=$is_draft). Refusing to modify without --allow-published." >&2
    exit 1
  fi

  ref_json="$(gh api "repos/${REPO}/git/ref/tags/${TAG}")"
  obj_type="$(printf '%s' "$ref_json" | jq -r '.object.type')"
  obj_sha="$(printf '%s' "$ref_json" | jq -r '.object.sha')"
  if [[ "$obj_type" == "tag" ]]; then
    TAG_COMMIT_SHA="$(gh api "repos/${REPO}/git/tags/${obj_sha}" --jq '.object.sha')"
  elif [[ "$obj_type" == "commit" ]]; then
    TAG_COMMIT_SHA="$obj_sha"
  else
    echo "Error: unexpected tag object type '$obj_type' for '$TAG'." >&2
    exit 1
  fi
  if [[ -n "$EXPECTED_SHA" && "$EXPECTED_SHA" != "$TAG_COMMIT_SHA" ]]; then
    echo "Error: --expected-sha ($EXPECTED_SHA) does not match tag '$TAG' commit ($TAG_COMMIT_SHA)." >&2
    exit 1
  fi

  compare_status="$(gh api "repos/${REPO}/compare/main...${TAG_COMMIT_SHA}" --jq '.status')"
  if [[ "$compare_status" != "identical" && "$compare_status" != "behind" ]]; then
    echo "Error: tag '$TAG' commit $TAG_COMMIT_SHA is not reachable from '$REPO' main (status=$compare_status)." >&2
    exit 1
  fi
fi

if [[ -n "$RUN_ID" ]]; then
  run_json="$(gh run view "$RUN_ID" --repo "$PRIVATE_REPO" --json status,conclusion,event,workflowName,url)"
  run_status="$(printf '%s' "$run_json" | jq -r '.status')"
  run_conclusion="$(printf '%s' "$run_json" | jq -r '.conclusion')"
  run_event="$(printf '%s' "$run_json" | jq -r '.event')"
  run_workflow="$(printf '%s' "$run_json" | jq -r '.workflowName')"
  if [[ "$run_status" != "completed" || "$run_conclusion" != "success" ]]; then
    echo "Error: private run $RUN_ID is not green (status=$run_status, conclusion=$run_conclusion)." >&2
    exit 1
  fi
  if [[ "$run_event" != "workflow_dispatch" ]]; then
    echo "Error: private run $RUN_ID event must be workflow_dispatch (got: $run_event)." >&2
    exit 1
  fi
  if [[ "$run_workflow" != "ShareX-Lite macOS CI" ]]; then
    echo "Error: private run $RUN_ID workflow mismatch (expected 'ShareX-Lite macOS CI', got: '$run_workflow')." >&2
    exit 1
  fi

  staging_tag="staging-sharex-lite-${VERSION}-run-${RUN_ID}"
  staging_json="$(gh release view "$staging_tag" --repo "$PRIVATE_REPO" --json isDraft,assets)"
  staging_is_draft="$(printf '%s' "$staging_json" | jq -r '.isDraft')"
  if [[ "$staging_is_draft" != "true" ]]; then
    echo "Error: staging release '$staging_tag' on '$PRIVATE_REPO' must be a draft (isDraft=$staging_is_draft)." >&2
    exit 1
  fi

  pkg_dir="$tmp_dir/artifact"
  mkdir -p "$pkg_dir"
  gh release download "$staging_tag" --repo "$PRIVATE_REPO" --dir "$pkg_dir"
else
  pkg_dir="$ARTIFACT_DIR"
  [[ -d "$pkg_dir" ]] || { echo "Error: --artifact-dir does not exist: $pkg_dir" >&2; exit 1; }
fi

if [[ -z "$TAG_COMMIT_SHA" ]]; then
  echo "Error: --expected-sha is required for offline --artifact-dir --dry-run verification." >&2
  exit 2
fi

verified_json="$(
  python3 - "$pkg_dir" "$REPO" "$VERSION" "$TAG_COMMIT_SHA" "$DMG_NAME" "$ZIP_NAME" "$RUN_ID" <<'PY'
import hashlib, json, re, sys
from pathlib import Path

pkg = Path(sys.argv[1])
repo = sys.argv[2]
version = sys.argv[3]
expected_sha = sys.argv[4]
dmg_name = sys.argv[5]
zip_name = sys.argv[6]
expected_run_id = sys.argv[7]

expected_entries = {dmg_name, zip_name, "SHA256SUMS.txt", "metadata.json"}
actual_entries = {p.name for p in pkg.iterdir()}
if actual_entries != expected_entries:
    raise SystemExit(
        f"Error: artifact directory entries mismatch.\n"
        f"  expected: {sorted(expected_entries)}\n"
        f"  actual:   {sorted(actual_entries)}"
    )

for name in sorted(expected_entries):
    p = pkg / name
    if p.is_symlink() or not p.is_file():
        raise SystemExit(f"Error: artifact entry is not a regular file: {name}")
    if p.stat().st_size == 0:
        raise SystemExit(f"Error: artifact entry is empty: {name}")

meta = json.loads((pkg / "metadata.json").read_text(encoding="utf-8"))
checks = {
    "repo": repo,
    "version": version,
    "arch": "arm64",
    "target": "aarch64-apple-darwin",
    "commit_sha": expected_sha,
    "runner": "meepbook-macos",
}
for k, want in checks.items():
    got = meta.get(k)
    if got != want:
        raise SystemExit(f"Error: metadata.json field '{k}' mismatch (expected {want!r}, got {got!r})")
if meta.get("is_release") is not True:
    raise SystemExit(f"Error: metadata.json field 'is_release' must be true (got {meta.get('is_release')!r})")
if expected_run_id and str(meta.get("run_id", "")) != expected_run_id:
    raise SystemExit(f"Error: metadata.json field 'run_id' mismatch (expected {expected_run_id!r}, got {meta.get('run_id')!r})")

meta_files = meta.get("files")
if not isinstance(meta_files, dict) or set(meta_files.keys()) != {dmg_name, zip_name}:
    raise SystemExit(f"Error: metadata.json 'files' keys mismatch: {meta_files!r}")

sum_lines = [l.strip() for l in (pkg / "SHA256SUMS.txt").read_text(encoding="utf-8").splitlines() if l.strip()]
if len(sum_lines) != 2:
    raise SystemExit(f"Error: SHA256SUMS.txt must contain exactly 2 lines (got {len(sum_lines)})")

sums = {}
for line in sum_lines:
    m = re.match(r'^([0-9A-Fa-f]{64})  ([A-Za-z0-9._-]+)$', line)
    if not m:
        raise SystemExit(f"Error: malformed SHA256SUMS.txt line: {line!r}")
    sums[m.group(2)] = m.group(1).upper()

if set(sums.keys()) != {dmg_name, zip_name}:
    raise SystemExit(f"Error: SHA256SUMS.txt filenames mismatch: {sorted(sums.keys())}")

computed = {}
for name in (dmg_name, zip_name):
    digest = hashlib.sha256((pkg / name).read_bytes()).hexdigest().upper()
    meta_hash = str(meta_files[name]).upper()
    if digest != meta_hash:
        raise SystemExit(f"Error: SHA256 mismatch vs metadata.json for {name} (computed={digest}, metadata={meta_hash})")
    if digest != sums[name]:
        raise SystemExit(f"Error: SHA256 mismatch vs SHA256SUMS.txt for {name} (computed={digest}, sums={sums[name]})")
    computed[name] = digest

print(json.dumps({
    "repo": repo,
    "version": version,
    "commit_sha": expected_sha,
    "signed": meta.get("signed", "unknown"),
    "notarized": bool(meta.get("notarized", False)),
    "profile": meta.get("profile", "unknown"),
    "run_url": meta.get("run_url", ""),
    "files": computed,
}))
PY
)"

echo "Verified macOS artifact:"
python3 -c 'import json,sys; print(json.dumps(json.loads(sys.argv[1]), indent=2))' "$verified_json"

if [[ $DRY_RUN -eq 1 ]]; then
  echo "[dry-run] Would upload $DMG_NAME and $ZIP_NAME to $REPO release $TAG and rebuild SHA256 table."
  exit 0
fi

gh release upload "$TAG" --repo "$REPO" --clobber "$pkg_dir/$DMG_NAME" "$pkg_dir/$ZIP_NAME"

updated_assets_json="$(gh release view "$TAG" --repo "$REPO" --json assets)"
body_file="$tmp_dir/RELEASE_BODY.md"

python3 - "$REPO" "$TAG" "$verified_json" "$updated_assets_json" "$body_file" <<'PY'
import json, sys
from pathlib import Path

repo, tag, verified_raw, assets_raw, out_path = sys.argv[1:]
verified = json.loads(verified_raw)["files"]
assets = json.loads(assets_raw)["assets"]

rows = {}
for asset in assets:
    name = asset["name"]
    digest = asset.get("digest") or ""
    if digest.startswith("sha256:"):
        digest_hex = digest.split(":", 1)[1].upper()
    else:
        digest_hex = ""

    if name in verified:
        if not digest_hex:
            raise SystemExit(f"Error: missing sha256 digest on uploaded macOS asset '{name}'")
        if digest_hex != verified[name]:
            raise SystemExit(
                f"Error: GitHub asset digest mismatch for {name}: github={digest_hex}, local={verified[name]}"
            )
        rows[name] = verified[name]
    else:
        if not digest_hex:
            raise SystemExit(f"Error: missing sha256 digest on existing release asset '{name}'")
        rows[name] = digest_hex

for name in verified:
    if name not in rows:
        raise SystemExit(f"Error: uploaded macOS asset '{name}' missing from release asset list")

lines = [
    f"**Changelog:** https://github.com/{repo}/blob/{tag}/CHANGELOG.md",
    "",
    "| File | SHA256 |",
    "| --- | --- |",
]
for name in sorted(rows):
    lines.append(f"| {name} | `{rows[name]}` |")

Path(out_path).write_text("\n".join(lines) + "\n", encoding="utf-8")
PY

gh release edit "$TAG" --repo "$REPO" --title "ShareX-Lite ${VERSION}" --notes-file "$body_file"

final_json="$(gh release view "$TAG" --repo "$REPO" --json assets,body,url,isDraft)"
python3 - "$verified_json" "$final_json" <<'PY'
import json, sys

verified = json.loads(sys.argv[1])["files"]
final = json.loads(sys.argv[2])
asset_names = {a["name"] for a in final["assets"]}
body = final["body"] or ""

for name, digest in verified.items():
    if name not in asset_names:
        raise SystemExit(f"Error: final release missing asset {name}")
    if f"| {name} | `{digest}` |" not in body:
        raise SystemExit(f"Error: final release body missing verified SHA256 row for {name}")

print(f"OK: updated {final['url']} (isDraft={final['isDraft']}, total_assets={len(asset_names)})")
PY
