#!/usr/bin/env bash
# VoiceGG Zero-Leak & Security Static Audit Gate
# Scans tracked repository files for PII/local paths, hardcoded secrets,
# unsafe Rust blocks, dangerous frontend XSS/eval sinks, and hardware/IDE fingerprints.
# Exits 0 if 100% clean, non-zero with file:line diagnostics if any issue is found.

set -euo pipefail

REPO_ROOT="$(git rev-parse --show-toplevel)"
cd "$REPO_ROOT"

FAILURES=0

report_matches() {
    local title="$1"
    local matches="$2"
    if [ -n "$matches" ]; then
        echo "" >&2
        echo "[FAIL] $title" >&2
        echo "$matches" >&2
        FAILURES=$((FAILURES + 1))
    else
        echo "[PASS] $title"
    fi
}

echo "============================================================"
echo "  VoiceGG Security & Zero-Leak Audit Gate"
echo "============================================================"

# 1. Personal local filesystem paths (excluding generic placeholder/test usernames)
PATH_MATCHES=""
if git grep -P '' -- README.md >/dev/null 2>&1; then
    PATH_MATCHES="$(git grep -n -I -P '(/(?:home|Users)/|C:\\Users\\)(?!(?:user|gamer|alice|bob|example|youruser)(?:[^a-zA-Z0-9._-]|$))[a-zA-Z][a-zA-Z0-9._-]*' -- ':!scripts/security-audit.sh' || true)"
else
    PATH_MATCHES="$(git grep -n -I -E '(/home/[a-zA-Z][a-zA-Z0-9._-]*|/Users/[a-zA-Z][a-zA-Z0-9._-]*|C:\\Users\\[a-zA-Z][a-zA-Z0-9._-]*)' -- ':!scripts/security-audit.sh' \
        | grep -v -E '(/home/|/Users/|C:\\Users\\)(user|gamer|alice|bob|example|youruser)([^a-zA-Z0-9._-]|$)' || true)"
fi
report_matches "No personal local filesystem paths (/home/<user>, /Users/<user>, C:\\Users\\)" "$PATH_MATCHES"

# 2. Hardcoded tokens, API keys, and private keys
SECRET_MATCHES="$(git grep -n -I -E '((^|[^a-zA-Z0-9_-])(ghp_|github_pat_|sk-[a-zA-Z0-9]|AKIA[0-9A-Z]{12,})|BEGIN ([A-Z0-9 ]+ )?PRIVATE KEY)' -- ':!scripts/security-audit.sh' || true)"
report_matches "No hardcoded tokens, API keys, or private keys" "$SECRET_MATCHES"

# 3. Rust unsafe blocks across all workspace crates
UNSAFE_MATCHES="$(git grep -n -I -E '\bunsafe[[:space:]]*(\{|fn\b|impl\b|trait\b)' -- '*.rs' || true)"
report_matches "Zero unsafe Rust blocks (#![forbid(unsafe_code)] enforced)" "$UNSAFE_MATCHES"

# 4. Dangerous frontend XSS / code-execution sinks
SINK_MATCHES="$(git grep -n -I -E '(\{@html|innerHTML|outerHTML|document\.write\(|\beval\(|new[[:space:]]+Function\()' -- 'app/src' ':!scripts/security-audit.sh' || true)"
report_matches "Zero dangerous frontend sinks ({@html, innerHTML, eval, new Function)" "$SINK_MATCHES"

# 5. Hardware & developer IDE fingerprints
FINGERPRINT_MATCHES="$(git grep -n -I -i -E '(CX31993|fifine|antigravity)' -- ':!scripts/security-audit.sh' || true)"
report_matches "Zero hardware or IDE fingerprints (CX31993, fifine, antigravity)" "$FINGERPRINT_MATCHES"

# 6. Forbidden tracked private/secret files
FORBIDDEN_FILES="$(git ls-files | grep -E '(^|/)\.env(\.[^e]|$)|(^|/)\.private/|\.(pem|key)$' || true)"
report_matches "No tracked .env, .private/, or private key files" "$FORBIDDEN_FILES"

echo "============================================================"
if [ "$FAILURES" -gt 0 ]; then
    echo "Security audit FAILED with $FAILURES failing check(s)." >&2
    exit 1
fi

echo "Security audit PASSED (all checks clean)."
exit 0
