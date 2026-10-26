#!/usr/bin/env bash
# Link both skills into each Codex home so Codex loads them natively: the
# worker skill, and the lead skill for a Codex lead.
# Usage: install-codex.sh [codex-home ...]   (default: $CODEX_HOME, else ~/.codex)
#   Pass every Codex home you use, e.g. one per account.
set -euo pipefail
skills=$(cd "$(dirname "${BASH_SOURCE[0]}")/skills" && pwd)
homes=("$@"); [ ${#homes[@]} -gt 0 ] || homes=("${CODEX_HOME:-$HOME/.codex}")
for h in "${homes[@]}"; do
  mkdir -p "$h/skills"
  for s in tmux-codex tmux-codex-worker; do
    dst=$h/skills/$s
    if [ -e "$dst" ] && [ ! -L "$dst" ]; then echo "skip $dst: exists and is not a link" >&2; continue; fi
    ln -sfn "$skills/$s" "$dst"
    echo "linked $dst -> $skills/$s"
  done
done
