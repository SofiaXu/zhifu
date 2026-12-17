#!/bin/sh
set -eu
name=${1:?expected job name}
case "$name" in *[!a-zA-Z0-9_-]*) exit 2;; esac
unit="zhifu-$name"
base="$HOME/.config/systemd/user"
export PATH="$HOME/.local/bin:$PATH"
case "${2:-register}" in
  run)
    export ZHIFU_MAINTENANCE=1
    exec python3 - "$name" <<'PY'
import json, os, subprocess, sys
p=json.loads(subprocess.check_output(['zhifu','schedule','preview',sys.argv[1]]))
j=p['job']
if j['agent']!='codex' or j['backend']!='systemd': raise SystemExit('Expected systemd Codex job')
cmd=['codex','exec','--ephemeral','--skip-git-repo-check','--sandbox','workspace-write','-C',os.path.expanduser('~/.zhifu')]
if j['model']: cmd+=['--model',j['model']]
os.execvp('codex',cmd+[p['prompt']])
PY
    ;;
  register)
    calendar=${3:?expected systemd calendar expression}
    systemd-analyze calendar "$calendar"
    zhifu schedule preview "$name" | python3 -c "import sys,json; j=json.load(sys.stdin)['job']; sys.exit(0 if j['backend']=='systemd' and j['agent']=='codex' else 1)"
    mkdir -p "$base" "$HOME/.local/lib/zhifu"
    install -m 700 "$0" "$HOME/.local/lib/zhifu/calendar.sh"
    set -C
    printf '[Service]\nType=oneshot\nExecStart=/bin/sh %%h/.local/lib/zhifu/calendar.sh %s run\n' "$name" > "$base/$unit.service"
    printf '[Timer]\nOnCalendar=%s\nPersistent=true\n[Install]\nWantedBy=timers.target\n' "$calendar" > "$base/$unit.timer"
    systemctl --user daemon-reload
    systemctl --user enable --now "$unit.timer"
    zhifu schedule bind "$name" "$unit.timer";;
  pause) systemctl --user disable --now "$unit.timer"; zhifu schedule pause "$name";;
  resume) systemctl --user enable --now "$unit.timer"; zhifu schedule resume "$name";;
  remove)
    systemctl --user disable --now "$unit.timer"
    rm -f -- "$base/$unit.timer" "$base/$unit.service"
    systemctl --user daemon-reload
    zhifu schedule cancel "$name";;
  *) exit 2;;
esac
