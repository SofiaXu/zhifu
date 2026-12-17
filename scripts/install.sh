#!/bin/sh
set -eu
base=$(CDPATH='' cd -- "$(dirname "$0")/.." && pwd)
bin=${ZHIFU_BIN_DIR:-"$HOME/.local/bin"}
skills=${ZHIFU_SKILLS_DIR:-"$HOME/.agents/skills"}
mkdir -p "$bin" "$skills"
for name in $(tr -d '[]," \r' < "$base/skills/manifest.json"); do
  test -f "$base/skills/$name/SKILL.md" || { echo "Missing skill $name" >&2; exit 1; }
done
for src in "$base"/skills/zhifu-*; do
  dst=$skills/$(basename "$src")
  if [ -e "$dst" ] && [ ! -f "$dst/.zhifu-managed" ]; then echo "Unmanaged skill $dst" >&2; exit 1; fi
done
if [ "${1:-}" = --wsl ]; then
  command -v wslpath >/dev/null
  if [ -z "${ZHIFU_WINDOWS_HOME:-}" ]; then
    profile=$(powershell.exe -NoProfile -NonInteractive -Command '[Console]::OutputEncoding = [System.Text.Encoding]::UTF8; $env:USERPROFILE' | tr -d '\r')
    ZHIFU_WINDOWS_HOME=$(wslpath -u "$profile")
  fi
  exe="$ZHIFU_WINDOWS_HOME/.local/bin/zhifu.exe"
  win="$ZHIFU_WINDOWS_HOME/.zhifu"
  test -x "$exe" && test -f "$win/state/format" || { echo 'Initialize the Windows copy first.' >&2; exit 1; }
  if [ -e "$HOME/.zhifu" ] || [ -L "$HOME/.zhifu" ]; then
    test "$(readlink -f "$HOME/.zhifu")" = "$(readlink -f "$win")" || { echo 'Existing WSL vault. Refusing to replace it.' >&2; exit 1; }
  else
    ln -s "$win" "$HOME/.zhifu"
  fi
  install -m 755 "$base/scripts/zhifu-wsl" "$bin/zhifu"
else
  if [ -n "${WSL_DISTRO_NAME:-}" ] || [ -e /proc/sys/fs/binfmt_misc/WSLInterop ]; then echo 'Use --wsl for a shared Windows vault' >&2; exit 1; fi
  exe="$base/bin/zhifu"
  if [ ! -x "$exe" ]; then exe="$base/target/release/zhifu"; fi
  install -m 755 "$exe" "$bin/zhifu"
  if [ -f "$base/web/dist/index.html" ]; then
    if [ -e "$bin/zhifu-web" ] && [ ! -f "$bin/zhifu-web/.zhifu-managed" ]; then echo 'Existing unmanaged web directory' >&2; exit 1; fi
    mkdir -p "$bin/zhifu-web"
    echo 1 > "$bin/zhifu-web/.zhifu-managed"
    cp -R "$base/web/dist/." "$bin/zhifu-web/"
  fi
  "$bin/zhifu" init
fi
for src in "$base"/skills/zhifu-*; do
  dst=$skills/$(basename "$src")
  mkdir -p "$dst"
  install -m 644 "$src/SKILL.md" "$dst/SKILL.md"
  echo 1 > "$dst/.zhifu-managed"
done
"$bin/zhifu" doctor
echo "Include $bin in PATH and restart your harness."
