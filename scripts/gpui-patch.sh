#!/usr/bin/env bash
set -euo pipefail

usage() {
  cat <<'EOF'
Usage: scripts/gpui-patch.sh <command>

Maintains third_party/gpui directly in-tree.

  check       verify third_party/gpui is present in-tree
  write       no-op (third_party/gpui is tracked directly in git)
  apply DIR   copy third_party/gpui into DIR/third_party/gpui
EOF
}

root=$(git rev-parse --show-toplevel)

case "${1:-}" in
  check)
    test -f "$root/third_party/gpui/gpui/Cargo.toml"
    test ! -e "$root/patches/gpui-liquid-glass.patch"
    echo "gpui-patch: third_party/gpui is tracked directly in-tree"
    ;;
  write)
    echo "gpui-patch: third_party/gpui is tracked directly in-tree"
    ;;
  apply)
    [[ $# -eq 2 ]] || { usage >&2; exit 2; }
    mkdir -p "$2/third_party/gpui"
    tar -C "$root/third_party/gpui" --exclude .DS_Store --exclude target -cf - . | tar -C "$2/third_party/gpui" -xf -
    echo "gpui-patch: copied third_party/gpui to $2/third_party/gpui"
    ;;
  -h | --help) usage ;;
  *) usage >&2; exit 2 ;;
esac
