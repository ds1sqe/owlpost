#!/usr/bin/env bash
# Link the worker skill into each Codex home so Codex loads it natively.
# Usage: install-codex.sh [codex-home ...]   (default: ~/.codex and ~/.codex-2 if present)
set -euo pipefail
src=$(cd "$(dirname "${BASH_SOURCE[0]}")/skills/tmux-codex-worker" && pwd)
homes=("$@"); [ ${#homes[@]} -gt 0 ] || for h in ~/.codex ~/.codex-2; do [ -d "$h" ] && homes+=("$h"); done
for h in "${homes[@]}"; do
  mkdir -p "$h/skills"
  dst=$h/skills/tmux-codex-worker
  if [ -e "$dst" ] && [ ! -L "$dst" ]; then echo "skip $dst: exists and is not a link" >&2; continue; fi
  ln -sfn "$src" "$dst"
  echo "linked $dst -> $src"
done
