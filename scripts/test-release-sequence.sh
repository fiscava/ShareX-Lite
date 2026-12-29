#!/usr/bin/env bash
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO_ROOT="$(cd "$SCRIPT_DIR/.." && pwd)"
TARGET_SCRIPT="$REPO_ROOT/.agents/skills/publish-release/scripts/run-release-sequence.sh"

TMP_ROOT="$(mktemp -d)"
trap 'rm -rf "$TMP_ROOT"' EXIT

PASS_COUNT=0
FAIL_COUNT=0

pass() {
  PASS_COUNT=$((PASS_COUNT + 1))
  echo "PASS [$1]"
}

fail() {
  FAIL_COUNT=$((FAIL_COUNT + 1))
  echo "FAIL [$1]: $2" >&2
}

# Source functions from run-release-sequence.sh without executing main.
# shellcheck source=../.agents/skills/publish-release/scripts/run-release-sequence.sh
source "$TARGET_SCRIPT"

# 1. detect_wedged_sibling_job: triggers when one sibling sits on checkout >10m and peer finished <2m
export SHAREX_RELEASE_NOW_EPOCH="1700001000"
WEDGED_JOBS_JSON='{
  "jobs": [
    {
      "id": 101,
      "name": "Windows package (x64)",
      "status": "completed",
      "conclusion": "success",
      "labels": ["windows-latest"],
      "created_at": "2023-11-14T22:13:20Z",
      "started_at": "2023-11-14T22:13:25Z",
      "completed_at": "2023-11-14T22:14:50Z",
      "steps": [
        {"name": "Set up job", "status": "completed", "conclusion": "success", "started_at": "2023-11-14T22:13:25Z", "completed_at": "2023-11-14T22:13:28Z"},
        {"name": "Run actions/checkout@v4", "status": "completed", "conclusion": "success", "started_at": "2023-11-14T22:13:28Z", "completed_at": "2023-11-14T22:13:45Z"},
        {"name": "Package", "status": "completed", "conclusion": "success", "started_at": "2023-11-14T22:13:45Z", "completed_at": "2023-11-14T22:14:50Z"}
      ]
    },
    {
      "id": 102,
      "name": "Windows package (arm64)",
      "status": "in_progress",
      "conclusion": null,
      "labels": ["windows-latest"],
      "created_at": "2023-11-14T22:13:20Z",
      "started_at": "2023-11-14T22:13:30Z",
      "steps": [
        {"name": "Set up job", "status": "completed", "conclusion": "success", "started_at": "2023-11-14T22:13:30Z", "completed_at": "2023-11-14T22:13:32Z"},
        {"name": "Run actions/checkout@v4", "status": "in_progress", "conclusion": null, "started_at": "2023-11-14T22:13:32Z"}
      ]
    }
  ]
}'
res="$(detect_wedged_sibling_job "$WEDGED_JOBS_JSON" 600 120)"
if [[ "$(jq -r '.wedged.id' <<<"$res")" == "102" && "$(jq -r '.wedged.phase' <<<"$res")" == "actions/checkout" ]]; then
  pass "detect-wedged-checkout"
else
  fail "detect-wedged-checkout" "unexpected result: $res"
fi

# 2. detect_wedged_sibling_job: ignores environment approval "waiting" status
WAITING_JOBS_JSON="$(jq '.jobs[1].status = "waiting"' <<<"$WEDGED_JOBS_JSON")"
res="$(detect_wedged_sibling_job "$WAITING_JOBS_JSON" 600 120)"
if [[ "$(jq -r '.wedged' <<<"$res")" == "null" ]]; then
  pass "ignore-waiting-env-approval"
else
  fail "ignore-waiting-env-approval" "should not flag waiting job: $res"
fi

# 3. detect_wedged_sibling_job: reports other active peer jobs so cancel waits
ACTIVE_PEER_JSON="$(jq '.jobs += [{"id": 103, "name": "Linux (x64)", "status": "in_progress", "labels": ["ubuntu-24.04"], "steps": []}]' <<<"$WEDGED_JOBS_JSON")"
res="$(detect_wedged_sibling_job "$ACTIVE_PEER_JSON" 600 120)"
if [[ "$(jq -r '.wedged.id' <<<"$res")" == "102" && "$(jq -r '.other_active_jobs[0]' <<<"$res")" == "Linux (x64)" ]]; then
  pass "wedged-reports-active-peer"
else
  fail "wedged-reports-active-peer" "unexpected result: $res"
fi

# 3b. detect_wedged_sibling_job: treats queued peer jobs as active so cancel waits
QUEUED_PEER_JSON="$(jq '.jobs += [{"id": 104, "name": "macOS (arm64)", "status": "queued", "labels": ["macos-latest"], "steps": []}]' <<<"$WEDGED_JOBS_JSON")"
res="$(detect_wedged_sibling_job "$QUEUED_PEER_JSON" 600 120)"
if [[ "$(jq -r '.wedged.id' <<<"$res")" == "102" && "$(jq -r '.other_active_jobs[0]' <<<"$res")" == "macOS (arm64)" ]]; then
  pass "wedged-reports-queued-peer"
else
  fail "wedged-reports-queued-peer" "unexpected result: $res"
fi

# Helper to run monitor_release_run with a mocked gh script in PATH
run_monitor_case() {
  local case_name="$1"
  local mock_script="$2"
  local expected_rc="$3"
  local max_retries="${4:-0}"
  local work="$TMP_ROOT/$case_name"
  mkdir -p "$work/bin" "$work/cwd"
  cat > "$work/bin/gh" <<<"$mock_script"
  chmod +x "$work/bin/gh"

  local rc=0
  timeout 15 bash -c '
    set -euo pipefail
    source "$1"
    cd "$2"
    export PATH="$3:$PATH"
    export STATE_DIR="$4"
    export SHAREX_RELEASE_CANCEL_POLL_SEC=0
    export SHAREX_RELEASE_NOW_EPOCH="1700001000"
    WEDGED_TIMEOUT_MIN=10
    MAX_WEDGED_RERUNS=2
    monitor_release_run "999" 0 "fiscava/ShareX-Lite" 0 "$5"
  ' _ "$TARGET_SCRIPT" "$work/cwd" "$work/bin" "$work" "$max_retries" > "$work/out.log" 2>&1 || rc=$?

  if [[ "$rc" -ne "$expected_rc" ]]; then
    fail "$case_name" "expected rc=$expected_rc, got rc=$rc; log=$(cat "$work/out.log")"
    return 1
  fi
  return 0
}

# 4. Hosted macOS pre-runner outage -> rerun --failed -> succeeds on attempt 2
if run_monitor_case "macos-outage-rerun-success" '#!/usr/bin/env bash
set -euo pipefail
count_file="$STATE_DIR/run_calls"
rerun_file="$STATE_DIR/reruns"
calls=0; [[ -f "$count_file" ]] && calls=$(cat "$count_file")
if [[ "$1" == "api" && "$2" == *"/actions/runs/999" ]]; then
  calls=$((calls + 1)); echo "$calls" > "$count_file"
  if [[ -f "$rerun_file" ]]; then
    jq -r "${4}" <<< "{\"status\":\"completed\",\"conclusion\":\"success\",\"html_url\":\"https://example.invalid/run/999\",\"run_attempt\":2}"
  else
    jq -r "${4}" <<< "{\"status\":\"completed\",\"conclusion\":\"failure\",\"html_url\":\"https://example.invalid/run/999\",\"run_attempt\":1}"
  fi
elif [[ "$1" == "api" && "$*" == *"/jobs?per_page=100"* ]]; then
  cat <<JSON
{"jobs":[
  {"id":1,"name":"Windows package (x64)","conclusion":"success","runner_name":"win-1","steps":[{"name":"Build","conclusion":"success"}]},
  {"id":2,"name":"Linux (x64)","conclusion":"success","runner_name":"lin-1","steps":[{"name":"Build","conclusion":"success"}]},
  {"id":3,"name":"macOS (arm64)","conclusion":"cancelled","runner_name":"","steps":[]}
]}
JSON
elif [[ "$1" == "run" && "$2" == "rerun" ]]; then
  echo "$*" >> "$rerun_file"
else
  echo "unexpected gh call: $*" >&2; exit 1
fi' 0 0; then
  if grep -q "rerun 999 --failed --repo fiscava/ShareX-Lite" "$TMP_ROOT/macos-outage-rerun-success/reruns"; then
    pass "macos-outage-rerun-success"
  else
    fail "macos-outage-rerun-success" "rerun --failed was not called"
  fi
fi

# 5. Hosted macOS retry cap stops retrying once --max-macos-retries is reached
if run_monitor_case "macos-outage-retry-cap" '#!/usr/bin/env bash
set -euo pipefail
rerun_file="$STATE_DIR/reruns"
attempt=1; [[ -f "$rerun_file" ]] && attempt=$(( $(wc -l < "$rerun_file") + 1 ))
if [[ "$1" == "api" && "$2" == *"/actions/runs/999" ]]; then
  jq -r "${4}" <<< "{\"status\":\"completed\",\"conclusion\":\"failure\",\"html_url\":\"https://example.invalid/run/999\",\"run_attempt\":${attempt}}"
elif [[ "$1" == "api" && "$*" == *"/jobs?per_page=100"* ]]; then
  cat <<JSON
{"jobs":[
  {"id":1,"name":"Linux (x64)","conclusion":"success","runner_name":"lin-1","steps":[{"name":"Build","conclusion":"success"}]},
  {"id":3,"name":"macOS (arm64)","conclusion":"cancelled","runner_name":"","steps":[]}
]}
JSON
elif [[ "$1" == "run" && "$2" == "rerun" ]]; then
  echo "$*" >> "$rerun_file"
elif [[ "$1" == "run" && "$2" == "view" ]]; then
  echo "mock-log"
fi' 1 1; then
  if [[ "$(wc -l < "$TMP_ROOT/macos-outage-retry-cap/reruns")" -eq 1 ]] && grep -q "Reached --max-macos-retries (1)" "$TMP_ROOT/macos-outage-retry-cap/out.log"; then
    pass "macos-outage-retry-cap"
  else
    fail "macos-outage-retry-cap" "expected exactly 1 retry and cap message"
  fi
fi

# 6. Real macOS compile/packaging failure (failed step) aborts without retry
if run_monitor_case "macos-real-failure-no-retry" '#!/usr/bin/env bash
set -euo pipefail
if [[ "$1" == "api" && "$2" == *"/actions/runs/999" ]]; then
  jq -r "${4}" <<< "{\"status\":\"completed\",\"conclusion\":\"failure\",\"html_url\":\"https://example.invalid/run/999\",\"run_attempt\":1}"
elif [[ "$1" == "api" && "$*" == *"/jobs?per_page=100"* ]]; then
  cat <<JSON
{"jobs":[
  {"id":3,"name":"macOS (arm64)","conclusion":"failure","runner_name":"mac-1","steps":[{"name":"Build macOS binaries","conclusion":"failure"}]}
]}
JSON
elif [[ "$1" == "run" && "$2" == "rerun" ]]; then
  echo "should-not-rerun" >> "$STATE_DIR/reruns"; exit 1
elif [[ "$1" == "run" && "$2" == "view" ]]; then
  echo "compile error"
fi' 1 0; then
  if [[ ! -f "$TMP_ROOT/macos-real-failure-no-retry/reruns" ]] && [[ -f "$TMP_ROOT/macos-real-failure-no-retry/cwd/release-run-999-job-3.log" ]]; then
    pass "macos-real-failure-no-retry"
  else
    fail "macos-real-failure-no-retry" "retried or missing failure log"
  fi
fi

# 7. Non-macOS (Linux) failure aborts without retry even if macOS also had an outage
if run_monitor_case "linux-failure-no-retry" '#!/usr/bin/env bash
set -euo pipefail
if [[ "$1" == "api" && "$2" == *"/actions/runs/999" ]]; then
  jq -r "${4}" <<< "{\"status\":\"completed\",\"conclusion\":\"failure\",\"html_url\":\"https://example.invalid/run/999\",\"run_attempt\":1}"
elif [[ "$1" == "api" && "$*" == *"/jobs?per_page=100"* ]]; then
  cat <<JSON
{"jobs":[
  {"id":2,"name":"Linux (x64)","conclusion":"failure","runner_name":"lin-1","steps":[{"name":"Build","conclusion":"failure"}]},
  {"id":3,"name":"macOS (arm64)","conclusion":"cancelled","runner_name":"","steps":[]}
]}
JSON
elif [[ "$1" == "run" && "$2" == "rerun" ]]; then
  echo "should-not-rerun" >> "$STATE_DIR/reruns"; exit 1
elif [[ "$1" == "run" && "$2" == "view" ]]; then
  echo "linux fail"
fi' 1 0; then
  if [[ ! -f "$TMP_ROOT/linux-failure-no-retry/reruns" ]]; then
    pass "linux-failure-no-retry"
  else
    fail "linux-failure-no-retry" "unexpectedly retried on Linux failure"
  fi
fi

# 8. Workflow-level cancelled aborts without retry
if run_monitor_case "workflow-cancelled-no-retry" '#!/usr/bin/env bash
set -euo pipefail
if [[ "$1" == "api" && "$2" == *"/actions/runs/999" ]]; then
  jq -r "${4}" <<< "{\"status\":\"completed\",\"conclusion\":\"cancelled\",\"html_url\":\"https://example.invalid/run/999\",\"run_attempt\":1}"
elif [[ "$1" == "api" && "$*" == *"/jobs?per_page=100"* ]]; then
  cat <<JSON
{"jobs":[
  {"id":3,"name":"macOS (arm64)","conclusion":"cancelled","runner_name":"","steps":[]}
]}
JSON
elif [[ "$1" == "run" && "$2" == "rerun" ]]; then
  echo "should-not-rerun" >> "$STATE_DIR/reruns"; exit 1
elif [[ "$1" == "run" && "$2" == "view" ]]; then
  echo "cancelled"
fi' 1 0; then
  if [[ ! -f "$TMP_ROOT/workflow-cancelled-no-retry/reruns" ]]; then
    pass "workflow-cancelled-no-retry"
  else
    fail "workflow-cancelled-no-retry" "unexpectedly retried manually cancelled workflow"
  fi
fi

# 9. macOS cancelled AFTER acquiring runner and running a step aborts without retry
if run_monitor_case "macos-cancelled-after-runner-no-retry" '#!/usr/bin/env bash
set -euo pipefail
if [[ "$1" == "api" && "$2" == *"/actions/runs/999" ]]; then
  jq -r "${4}" <<< "{\"status\":\"completed\",\"conclusion\":\"failure\",\"html_url\":\"https://example.invalid/run/999\",\"run_attempt\":1}"
elif [[ "$1" == "api" && "$*" == *"/jobs?per_page=100"* ]]; then
  cat <<JSON
{"jobs":[
  {"id":3,"name":"macOS (arm64)","conclusion":"cancelled","runner_name":"mac-hosted-1","steps":[{"name":"Set up job","conclusion":"success"}]}
]}
JSON
elif [[ "$1" == "run" && "$2" == "rerun" ]]; then
  echo "should-not-rerun" >> "$STATE_DIR/reruns"; exit 1
elif [[ "$1" == "run" && "$2" == "view" ]]; then
  echo "cancelled after runner"
fi' 1 0; then
  if [[ ! -f "$TMP_ROOT/macos-cancelled-after-runner-no-retry/reruns" ]]; then
    pass "macos-cancelled-after-runner-no-retry"
  else
    fail "macos-cancelled-after-runner-no-retry" "unexpectedly retried macOS cancelled after runner"
  fi
fi

# 10. Wedged sibling job cancel + single-job rerun -> succeeds
if run_monitor_case "wedged-sibling-cancel-and-rerun" '#!/usr/bin/env bash
set -euo pipefail
phase_file="$STATE_DIR/phase"
phase="running"; [[ -f "$phase_file" ]] && phase=$(cat "$phase_file")
if [[ "$1" == "api" && "$2" == *"/actions/runs/999" ]]; then
  if [[ "$phase" == "running" ]]; then
    jq -r "${4}" <<< "{\"status\":\"in_progress\",\"conclusion\":null,\"html_url\":\"https://example.invalid/run/999\",\"run_attempt\":1}"
  elif [[ "$phase" == "cancelled" ]]; then
    jq -r "${4}" <<< "{\"status\":\"completed\",\"conclusion\":\"cancelled\",\"html_url\":\"https://example.invalid/run/999\",\"run_attempt\":1}"
  else
    jq -r "${4}" <<< "{\"status\":\"completed\",\"conclusion\":\"success\",\"html_url\":\"https://example.invalid/run/999\",\"run_attempt\":2}"
  fi
elif [[ "$1" == "api" && "$*" == *"/jobs?per_page=100"* ]]; then
  cat <<JSON
{"jobs":[
  {"id":101,"name":"Windows package (x64)","status":"completed","conclusion":"success","labels":["windows-latest"],"created_at":"2023-11-14T22:13:20Z","started_at":"2023-11-14T22:13:25Z","completed_at":"2023-11-14T22:14:50Z","steps":[{"name":"Set up job","status":"completed","conclusion":"success","started_at":"2023-11-14T22:13:25Z","completed_at":"2023-11-14T22:13:28Z"},{"name":"Run actions/checkout@v4","status":"completed","conclusion":"success","started_at":"2023-11-14T22:13:28Z","completed_at":"2023-11-14T22:13:45Z"}]},
  {"id":102,"name":"Windows package (arm64)","status":"in_progress","conclusion":null,"labels":["windows-latest"],"created_at":"2023-11-14T22:13:20Z","started_at":"2023-11-14T22:13:30Z","steps":[{"name":"Set up job","status":"completed","conclusion":"success","started_at":"2023-11-14T22:13:30Z","completed_at":"2023-11-14T22:13:32Z"},{"name":"Run actions/checkout@v4","status":"in_progress","conclusion":null,"started_at":"2023-11-14T22:13:32Z"}]}
]}
JSON
elif [[ "$1" == "run" && "$2" == "cancel" ]]; then
  echo "cancelled" > "$phase_file"
  echo "$*" >> "$STATE_DIR/actions.log"
elif [[ "$1" == "run" && "$2" == "rerun" ]]; then
  echo "reran" > "$phase_file"
  echo "$*" >> "$STATE_DIR/actions.log"
fi' 0 0; then
  if grep -q "cancel 999 --repo fiscava/ShareX-Lite" "$TMP_ROOT/wedged-sibling-cancel-and-rerun/actions.log" \
    && grep -q "rerun 999 --repo fiscava/ShareX-Lite --job 102" "$TMP_ROOT/wedged-sibling-cancel-and-rerun/actions.log"; then
    pass "wedged-sibling-cancel-and-rerun"
  else
    fail "wedged-sibling-cancel-and-rerun" "expected cancel + --job 102 rerun"
  fi
fi

# 10b. Wedged sibling job with queued peer does NOT cancel the run
if run_monitor_case "wedged-sibling-queued-peer-no-cancel" '#!/usr/bin/env bash
set -euo pipefail
poll_file="$STATE_DIR/polls"
polls=0; [[ -f "$poll_file" ]] && polls=$(cat "$poll_file")
if [[ "$1" == "api" && "$2" == *"/actions/runs/999" ]]; then
  polls=$((polls + 1)); echo "$polls" > "$poll_file"
  if [[ "$polls" -eq 1 ]]; then
    jq -r "${4}" <<< "{\"status\":\"in_progress\",\"conclusion\":null,\"html_url\":\"https://example.invalid/run/999\",\"run_attempt\":1}"
  else
    jq -r "${4}" <<< "{\"status\":\"completed\",\"conclusion\":\"success\",\"html_url\":\"https://example.invalid/run/999\",\"run_attempt\":1}"
  fi
elif [[ "$1" == "api" && "$*" == *"/jobs?per_page=100"* ]]; then
  cat <<JSON
{"jobs":[
  {"id":101,"name":"Windows package (x64)","status":"completed","conclusion":"success","labels":["windows-latest"],"created_at":"2023-11-14T22:13:20Z","started_at":"2023-11-14T22:13:25Z","completed_at":"2023-11-14T22:14:50Z","steps":[{"name":"Set up job","status":"completed","conclusion":"success","started_at":"2023-11-14T22:13:25Z","completed_at":"2023-11-14T22:13:28Z"},{"name":"Run actions/checkout@v4","status":"completed","conclusion":"success","started_at":"2023-11-14T22:13:28Z","completed_at":"2023-11-14T22:13:45Z"}]},
  {"id":102,"name":"Windows package (arm64)","status":"in_progress","conclusion":null,"labels":["windows-latest"],"created_at":"2023-11-14T22:13:20Z","started_at":"2023-11-14T22:13:30Z","steps":[{"name":"Set up job","status":"completed","conclusion":"success","started_at":"2023-11-14T22:13:30Z","completed_at":"2023-11-14T22:13:32Z"},{"name":"Run actions/checkout@v4","status":"in_progress","conclusion":null,"started_at":"2023-11-14T22:13:32Z"}]},
  {"id":104,"name":"macOS (arm64)","status":"queued","conclusion":null,"labels":["macos-latest"],"steps":[]}
]}
JSON
elif [[ "$1" == "run" && ( "$2" == "cancel" || "$2" == "rerun" ) ]]; then
  echo "$*" >> "$STATE_DIR/actions.log"
  exit 1
fi' 0 0; then
  if [[ ! -f "$TMP_ROOT/wedged-sibling-queued-peer-no-cancel/actions.log" ]] \
    && grep -q "waiting for active peer jobs (macOS (arm64))" "$TMP_ROOT/wedged-sibling-queued-peer-no-cancel/out.log"; then
    pass "wedged-sibling-queued-peer-no-cancel"
  else
    fail "wedged-sibling-queued-peer-no-cancel" "should not cancel when a peer job is queued"
  fi
fi

# 11. Storage check passes under limit and fails over limit
run_storage_case() {
  local case_name="$1"
  local size_bytes="$2"
  local expected_rc="$3"
  local work="$TMP_ROOT/$case_name"
  mkdir -p "$work/bin"
  cat > "$work/bin/gh" <<MOCK
#!/usr/bin/env bash
set -euo pipefail
ep="\${3:-}"
if [[ "\$ep" == "repos/fiscava/ShareX-Lite" ]]; then
  echo '{"private":false}'
elif [[ "\$ep" == "orgs/ShareX/repos?type=private&per_page=100" ]]; then
  echo '[{"full_name":"ShareX/private-a"}]'
elif [[ "\$ep" == "repos/fiscava/ShareX-Lite/actions/artifacts?per_page=100" ]]; then
  echo '{"artifacts":[{"size_in_bytes":1048576,"expired":false}]}'
elif [[ "\$ep" == "repos/ShareX/private-a/actions/artifacts?per_page=100" ]]; then
  echo '{"artifacts":[{"size_in_bytes":${size_bytes},"expired":false},{"size_in_bytes":999999999,"expired":true}]}'
fi
MOCK
  chmod +x "$work/bin/gh"
  local rc=0
  (
    export PATH="$work/bin:$PATH"
    GH_TARGET_REPO="fiscava/ShareX-Lite"
    STORAGE_ORG="ShareX"
    STORAGE_LIMIT_MB=450
    SKIP_STORAGE_CHECK=0
    PASSTHROUGH_ARGS=()
    run_storage_check_step
  ) > "$work/out.log" 2>&1 || rc=$?
  if [[ "$rc" -eq "$expected_rc" ]]; then
    pass "$case_name"
  else
    fail "$case_name" "expected rc=$expected_rc got rc=$rc; log=$(cat "$work/out.log")"
  fi
}

run_storage_case "storage-under-limit" $((100 * 1024 * 1024)) 0
run_storage_case "storage-over-limit" $((460 * 1024 * 1024)) 1

# 12. SHA lock catches --expected-sha mismatch and mid-check HEAD drift
SHA_REPO="$TMP_ROOT/sha-repo"
mkdir -p "$SHA_REPO"
git -C "$SHA_REPO" init -q -b main
git -C "$SHA_REPO" config user.name "Test"
git -C "$SHA_REPO" config user.email "test@example.com"
echo "a" > "$SHA_REPO/a.txt"
git -C "$SHA_REPO" add a.txt
git -C "$SHA_REPO" commit -q -m "chore: init"
SHA1="$(git -C "$SHA_REPO" rev-parse HEAD)"
echo "b" > "$SHA_REPO/b.txt"
git -C "$SHA_REPO" add b.txt
git -C "$SHA_REPO" commit -q -m "chore: second"
SHA2="$(git -C "$SHA_REPO" rev-parse HEAD)"

rc=0
(
  cd "$SHA_REPO"
  PUSH_REMOTE="origin"
  TARGET_BRANCH="main"
  EXPECTED_SHA="$SHA1"
  PASSTHROUGH_ARGS=("--no-push")
  lock_target_commit_sha
) > "$TMP_ROOT/sha-mismatch.log" 2>&1 || rc=$?
if [[ "$rc" -ne 0 ]] && grep -q "does not match --expected-sha" "$TMP_ROOT/sha-mismatch.log"; then
  pass "sha-lock-expected-mismatch"
else
  fail "sha-lock-expected-mismatch" "expected abort on mismatched --expected-sha"
fi

rc=0
(
  cd "$SHA_REPO"
  PUSH_REMOTE="origin"
  TARGET_BRANCH="main"
  EXPECTED_SHA="$SHA2"
  PASSTHROUGH_ARGS=("--no-push")
  lock_target_commit_sha
  git reset -q --hard "$SHA1"
  verify_locked_commit_sha
) > "$TMP_ROOT/sha-drift.log" 2>&1 || rc=$?
if [[ "$rc" -ne 0 ]] && grep -q "unexpected HEAD drift" "$TMP_ROOT/sha-drift.log"; then
  pass "sha-lock-midcheck-drift"
else
  fail "sha-lock-midcheck-drift" "expected abort on mid-check drift"
fi

# 13. Manual gate upfront notice mentions windows-signing
gate_out="$(cd "$REPO_ROOT" && warn_manual_gates_upfront)"
if grep -q "windows-signing" <<<"$gate_out" && grep -q "~20 min" <<<"$gate_out"; then
  pass "manual-gate-upfront-notice"
else
  fail "manual-gate-upfront-notice" "unexpected notice: $gate_out"
fi

echo "Summary: ${PASS_COUNT} passed, ${FAIL_COUNT} failed."
[[ "$FAIL_COUNT" -eq 0 ]]
