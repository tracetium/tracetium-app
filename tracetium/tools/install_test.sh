#!/usr/bin/env bash
# R0 install test (Linux, .deb): install → launch the INSTALLED binary (real window, --smoke) → check the report → uninstall.
# Usage: install_test.sh <path/to/tracetium_*.deb> <out-dir>     (needs root or sudo; DISPLAY or xvfb-run)
# -E (errtrace): the ERR trap must also fire for a failing command INSIDE a function (`run` below) – without it errexit
# ended the script silently with the binary's own exit code (CI: bare "exit code 101", R20261102T1528)
set -Eeuo pipefail
# fd 3 / 4 = the job's own stderr / stdout: the trap runs inside `run`, whose output is redirected into a log file
exec 3>&2 4>&1
deb="$1"; out="${2:-install-test-out}"; mkdir -p "$out"
# CI gate (R20261102T1212): on any failing step print WHICH command failed, its exit code and the tail of the newest
# log as a GitHub ::error annotation – the run summary (CI_STATUS.md) then names the cause instead of a bare exit code
on_err() {
  local rc=$? line=$1 cmd=$2 last
  last=$(ls -t "$out"/*.log 2>/dev/null | head -1)
  local tail_txt=""
  [ -n "$last" ] && tail_txt=$(tail -n 8 "$last" | tr '\n' ' ' | tr -d '\r' | cut -c1-900)
  echo "install_test.sh line $line (callers ${BASH_LINENO[*]}) exit $rc: $cmd | $(basename "${last:-none}"): $tail_txt" | tee -a "$out/steps.log" >&3
  echo "::error title=install test line $line (exit $rc)::$cmd | $(basename "${last:-none}"): $tail_txt" >&4
  # any Rust panic message in the logs, and the tail of every log, into the job log (artifacts may not be readable)
  grep -h -A3 "panicked at" "$out"/*.log 2>/dev/null | head -n 20 | sed 's/^/panic: /' >&3 || true
  for f in $(ls -t "$out"/*.log 2>/dev/null | head -n 6); do echo "--- $(basename "$f") (tail)" >&3; tail -n 15 "$f" >&3; done
  trap - ERR
  exit $rc
}
trap 'on_err $LINENO "$BASH_COMMAND"' ERR
SUDO=""; [ "$(id -u)" = 0 ] || SUDO=sudo
size=$(stat -c %s "$deb")
# Q-141 (same as install_test.ps1): every installer call has a time limit (INSTALLER_TIMEOUT s, default 300) and must
# not start the app – afterwards no tracetium process may run that was not running before the call
INST_T="${INSTALLER_TIMEOUT:-300}"
app_pids() { pgrep -x tracetium 2>/dev/null | sort || true; }
no_app_started() {  # <label> <pids before the call>
  local new
  new=$(comm -13 <(printf '%s\n' $2 | sort) <(app_pids) | tr '\n' ' ')
  if [ -n "${new// /}" ]; then
    for q in $new; do $SUDO kill -9 "$q" 2>/dev/null || true; done
    echo "::error title=installer started the app::$1 started tracetium (pids $new) – an installer call must never start it" >&4
    echo "$1 started tracetium (pids $new)" >> "$out/steps.log"
    return 1
  fi
  echo "$1: no app process started" >> "$out/steps.log"
}
# Q-360 (same change as install_test.ps1, which saves and restores the user's Windows install around the test): the
# .deb is system-wide and the test replaces and removes it - on a runner machine where a tracetium package was already
# installed the test says so (it cannot reinstall an unknown package file); install_test.ps1 restores the Windows one.
prev_pkg=$(dpkg-query -W -f='${Version}' tracetium 2>/dev/null || true)
before=$(app_pids)
$SUDO timeout -k 10 "$INST_T" dpkg -i "$deb" > "$out/install.log" 2>&1
sleep 2; no_app_started install "$before"
bin=$(command -v tracetium)
run() { if [ -n "${DISPLAY:-}" ]; then "$@"; else xvfb-run -a -s "-screen 0 1600x1000x24" "$@"; fi; }
# CI fix (desktop 45967625030 on b45a704, Windows): a --smoke step did not end for 40 min and the whole install test hit
# the job's 45-min limit with no FAILED line. Every app step that is not a ui-script (those have UI_T) runs under a
# time limit too: APP_STEP_TIMEOUT s, default 600 (normal: seconds). A hung step fails at once and names itself.
APP_T="${APP_STEP_TIMEOUT:-600}"
app_step() {
  local rc=0 pre=()
  if [ "$1" = run ]; then pre=(run); shift; fi
  "${pre[@]}" timeout -k 10 "$APP_T" "$@" || rc=$?
  if [ "$rc" -eq 124 ] || [ "$rc" -eq 137 ]; then
    echo "install_test.sh: app step '$*' timed out after ${APP_T} s (exit $rc)" | tee -a "$out/steps.log" >&3
    echo "::error title=app step $2 timed out::app step '$*' did not finish within ${APP_T} s" >&4
    trap - ERR
    exit 1
  fi
  return "$rc"
}
# Q-001 (audit 2026-11-10 #2): every --ui-script step runs under a timeout (timeout_s of install_steps.json, 120 s;
# UI_STEP_TIMEOUT overrides it, e.g. to prove this guard). A hung step fails the test at once and names the ui-script
# instead of blocking the job for hours. Other exit codes keep their old meaning (the JSON reports are checked below).
ui_step() {
  local name=$1 rc=0; shift
  "$@" || rc=$?
  if [ "$rc" -eq 124 ] || [ "$rc" -eq 137 ]; then
    echo "install_test.sh: ui-script step '$name' timed out after ${UI_T} s (exit $rc)" | tee -a "$out/steps.log" >&3
    echo "::error title=ui-script $name timed out::ui-script step '$name' did not finish within ${UI_T} s" >&4
    for f in "$out/run_ui_script_$name.log"; do [ -f "$f" ] && { echo "--- $(basename "$f") (tail)" >&3; tail -n 15 "$f" >&3; }; done
    trap - ERR
    exit 1
  fi
  return "$rc"
}
t0=$(date +%s%N)
app_step run "$bin" --smoke "$out/smoke.json" > "$out/run.log" 2>&1
t1=$(date +%s%N)
wall_ms=$(( (t1 - t0) / 1000000 ))
# R1: the installed app opens the synthetic sample project and draws every sheet (no private data)
app_step "$bin" --write-sample "$out/sample" > /dev/null 2>> "$out/write_sample.log"
app_step run "$bin" --smoke "$out/smoke_project.json" --open "$out/sample/Demo.PrjPcb" --smoke-edit > "$out/run_project.log" 2>&1
# Open usability (bug 2026-10-31): `tracetium <file>` ("Open with") with a quoted path ("Copy as path"), with the
# project's folder, and a missing path (readable sentence, no os error code) – same resolver as File › Open Project…
app_step run "$bin" --smoke "$out/smoke_open_quoted.json" "\"$out/sample/Demo.PrjPcb\"" > "$out/run_open_quoted.log" 2>&1
app_step run "$bin" --smoke "$out/smoke_open_folder.json" "$out/sample" > "$out/run_open_folder.log" 2>&1
app_step run "$bin" --smoke "$out/smoke_open_missing.json" "$out/no-such-folder/X.PrjPcb" > "$out/run_open_missing.log" 2>&1 || true
# Q-042 spec §7: the preview budget of the router sessions measured IN the installed binary – 600 scripted preview
# updates per session kind on the dense synthetic board, no window; the report is checked below (p95 < 16 ms each)
app_step "$bin" --route-budget "$out/route_budget.json" > "$out/route_budget.log" 2>&1 || true
# Q-304: the build machine is shared by both CI jobs and the runners' cargo (run 47770496802: skew p95 28.1 ms with p50
# 11.7 ms, 2.7 ms when idle) – a report over budget is measured ONCE more and that second report is checked; a real
# regression is over budget both times. The first report stays as route_budget.first.json.
# R20261219T1037: up to TWO re-measurements, each after a 15 s pause (desktop run 50460779559, linux-wsl: every kind
# ~2x slower than on an idle machine, skew p95 16.5 ms over the 16 ms budget); a real regression is over in all three.
for rb_try in 1 2; do
  if python3 -c 'import json,sys; r=json.load(open(sys.argv[1])); sys.exit(0 if r.get("ok") is True else 1)' "$out/route_budget.json" 2>/dev/null; then break; fi
  echo "::warning title=route budget re-measured (busy build machine, Q-304)::--route-budget report over budget or missing (re-measure $rb_try of 2)" >&4
  if [ "$rb_try" = 1 ]; then mv -f "$out/route_budget.json" "$out/route_budget.first.json" 2>/dev/null || true; fi
  sleep 15
  app_step "$bin" --route-budget "$out/route_budget.json" > "$out/route_budget.retry$rb_try.log" 2>&1 || true
done
# Q-212 (Q-177 check 4): headless text-render timing (no window, no GPU) of the sample's most text-heavy sheet; the
# report names the sheet only by its alias – checked below
app_step "$bin" --text-bench "$out/text_bench.json" "$out/sample/Demo.PrjPcb" --frames 60 > "$out/text_bench.log" 2>&1 || true
# Q-225 (D-111): headless design export of the sample for an AI review (no window, no GPU): design.json + design.md +
# PNG tiles of every sheet; stdout names the counts – checked below
ed_rc=0; app_step "$bin" --export-design "$out/sample/Demo.PrjPcb" "$out/export_design" > "$out/export_design.log" 2> "$out/export_design.err" || ed_rc=$?
echo "$ed_rc" > "$out/export_design.rc"
# Q-237: the sample's board for a mechanical design program (no window): JSON file + one STEP file per board and model
ms_rc=0; app_step "$bin" --mcad-snapshot "$out/sample/Demo.PrjPcb" --out "$out/mcad.json" --models-dir "$out/mcad_step" > "$out/mcad.log" 2> "$out/mcad.err" || ms_rc=$?
echo "$ms_rc" > "$out/mcad.rc"
# Q-005: the ui-script steps are defined ONCE in tools/install_steps.json (order, sample folders, fixtures, config
# folder) and run by the loop below; install_test.ps1 runs the same file. The checks of the saved files follow.
# Linux-only steps (platform "linux") run through their hook_<script> function (fake helper programs, buses).
# audit F-E03 (R20261105T1110): File › Open Project… without an xdg desktop portal (no session bus) → the app's own
# path window; a fake `zenity` first on PATH records any attempt to start the old helper program
hook_nodialog() {
  mkdir -p "$out/fakebin" "$out/nobus"
  printf '#!/bin/sh\necho "$0 $*" >> "%s/zenity_called.txt"\nexit 1\n' "$out" > "$out/fakebin/zenity"; chmod +x "$out/fakebin/zenity"
  ui_step nodialog run timeout -k 10 "$UI_T" env -u DBUS_SESSION_BUS_ADDRESS XDG_RUNTIME_DIR="$out/nobus" PATH="$out/fakebin:$PATH" "$bin" --ui-script nodialog "$out/ui_script_nodialog.json" "$out/sample_nodialog/Demo.PrjPcb" > "$out/run_ui_script_nodialog.log" 2>&1 || true
}
# audit F-E08: toast › Open folder through the xdg desktop portal OpenURI – a PRIVATE session bus (dbus-daemon) with
# the binary's stand-in portal (TRACETIUM_TEST_PRIVATE_BUS=1); a fake xdg-open / gio / nautilus first on PATH records
# any helper program start (there must be none); the folder the portal received = the Gerber output folder
hook_openfolder() {
  mkdir -p "$out/fakebin_of"
  for h in xdg-open gio nautilus dolphin thunar; do
    printf '#!/bin/sh\necho "$0 $*" >> "%s/openfolder_helper_called.txt"\nexit 1\n' "$out" > "$out/fakebin_of/$h"; chmod +x "$out/fakebin_of/$h"
  done
  if command -v dbus-daemon > /dev/null; then
    dbus-daemon --session --nofork --print-address=1 > "$out/openfolder_bus.txt" 2> "$out/openfolder_bus.log" & of_bus=$!
    for _ in $(seq 50); do [ -s "$out/openfolder_bus.txt" ] && break; sleep 0.1; done
    ui_step openfolder run timeout -k 10 "$UI_T" env DBUS_SESSION_BUS_ADDRESS="$(head -1 "$out/openfolder_bus.txt")" TRACETIUM_TEST_PRIVATE_BUS=1 PATH="$out/fakebin_of:$PATH" "$bin" --ui-script openfolder "$out/ui_script_openfolder.json" "$out/sample_openfolder/Demo.PrjPcb" > "$out/run_ui_script_openfolder.log" 2>&1 || true
    kill $of_bus 2> /dev/null || true
  else
    echo '{"ok": null, "skipped": "no dbus-daemon on this machine"}' > "$out/ui_script_openfolder.json"
  fi
}
steps_json="$(dirname "$0")/install_steps.json"
UI_T="${UI_STEP_TIMEOUT:-$(python3 -c 'import json,sys; print(json.load(open(sys.argv[1]))["timeout_s"])' "$steps_json")}"
# one line per step: script|report|project|fresh folders (comma)|config_dir|copy from|copy to|platform|fixtures (0/1)|
# timeout s (the step's own timeout_s, else the default; UI_STEP_TIMEOUT overrides both)|legacy config folder (Q-132)|
# group id (Q-313 step 1b: tools/install_step_groups.py; steps of one group share a resource and will run in one worker;
# the serial loop below ignores it). --check fails the test when a resource sits in two groups or a project has no writer.
python3 "$(dirname "$0")/install_step_groups.py" --check "$steps_json" > "$out/step_groups.txt" 2> "$out/step_groups.log"
python3 - "$steps_json" "$UI_T" "${UI_STEP_TIMEOUT:-}" "$out/step_groups.txt" > "$out/steps.tsv" <<'PY'
import json, sys
grp = {}
for ln in open(sys.argv[4]):
    i, script, g = ln.rstrip().split("|")
    grp[int(i)] = (script, g)
for i, s in enumerate(json.load(open(sys.argv[1]))["steps"]):
    if grp.get(i, ("", ""))[0] != s["script"]:
        sys.exit(f"step_groups.txt line {i} does not name step '{s['script']}'")
    ca = s.get("copy_after") or ["-", "-"]
    t = sys.argv[3] or str(s.get("timeout_s") or sys.argv[2])
    print("|".join([s["script"], s["report"], s.get("project") or "-", ",".join(s["fresh"]) or "-",
                    s.get("config_dir") or "-", ca[0], ca[1], s.get("platform") or "all", "1" if s.get("fixtures") else "0", t,
                    s.get("legacy_config_dir") or "-", grp[i][1]]))
PY
UI_T_DEFAULT="$UI_T"
# Q-237: the Fusion add-in goes into a folder of the test, not into the one of the user
export TRACETIUM_AUTODESK_DIR="$out/autodesk"
# Q-183: steps whose sample files get a byte patch ("patch" in install_steps.json: find / replace hex, applied only when
# the find bytes occur exactly once; the number of hits goes to patch_<script>.txt and the step's check reads it)
python3 -c 'import json,sys; [print(s["script"]) for s in json.load(open(sys.argv[1]))["steps"] if s.get("patch")]' "$steps_json" > "$out/patch_steps.txt"
# Q-353: steps with their own Documents folder ("documents_dir": TRACETIUM_DOCUMENTS_DIR, so the app's Projects /
# Templates folders are sandboxed in $out): one line script|folder
python3 -c 'import json,sys; [print(s["script"] + "|" + s["documents_dir"]) for s in json.load(open(sys.argv[1]))["steps"] if s.get("documents_dir")]' "$steps_json" > "$out/docs_steps.txt"
while IFS='|' read -r -u 9 name report project fresh cfg cfrom cto plat fx tmo lcfg _grp; do
  UI_T="${tmo:-$UI_T_DEFAULT}"
  [ "$plat" = all ] || [ "$plat" = linux ] || continue
  if [ "$fresh" != - ]; then
    for d in ${fresh//,/ }; do "$bin" --write-sample "$out/$d" > /dev/null 2>> "$out/write_sample.log"; done
  fi
  [ "$lcfg" = - ] || mkdir -p "$out/$lcfg"
  if [ "$fx" = 1 ]; then
    python3 - "$steps_json" "$name" "$out" <<'PY'
import json, os, sys
for s in json.load(open(sys.argv[1]))["steps"]:
    if s["script"] == sys.argv[2]:
        for f in s.get("fixtures", []):
            os.makedirs(os.path.dirname(os.path.join(sys.argv[3], f["path"])), exist_ok=True)
            with open(os.path.join(sys.argv[3], f["path"]), "w", newline="\n") as h:
                h.write("".join(x + "\n" for x in f["lines"]))
PY
  fi
  if grep -qx "$name" "$out/patch_steps.txt"; then
    python3 - "$steps_json" "$name" "$out" <<'PY'
import json, os, sys
for s in json.load(open(sys.argv[1]))["steps"]:
    if s["script"] == sys.argv[2]:
        hits = []
        for p in s["patch"]:
            f = os.path.join(sys.argv[3], p["path"])
            b = open(f, "rb").read()
            find, rep = bytes.fromhex(p["find"]), bytes.fromhex(p["replace"])
            hits.append(b.count(find))
            if hits[-1] == 1 and len(find) == len(rep):
                open(f, "wb").write(b.replace(find, rep))
        open(os.path.join(sys.argv[3], "patch_" + sys.argv[2] + ".txt"), "w").write(" ".join(map(str, hits)))
PY
  fi
  if declare -F "hook_$name" > /dev/null; then
    "hook_$name"
  else
    args=("$bin" --ui-script "$name" "$out/$report")
    [ "$project" = - ] || args+=("$out/$project/Demo.PrjPcb")
    envs=()
    if [ "$cfg" != - ]; then mkdir -p "$out/$cfg"; envs=(env TRACETIUM_CONFIG_DIR="$out/$cfg"); fi
    # Q-132: the previous product name's config folder of the step (taken over once at start)
    [ "$lcfg" = - ] || envs+=("ESENCIUM_CONFIG_DIR=$out/$lcfg") # legacy name, migration only
    # no line for the step = no own Documents folder (grep exit 1 must not end the script under set -e -o pipefail)
    docs="$(grep "^$name|" "$out/docs_steps.txt" | cut -d'|' -f2 || true)"
    if [ -n "$docs" ]; then
      mkdir -p "$out/$docs"
      [ ${#envs[@]} -gt 0 ] || envs=(env)
      envs+=("TRACETIUM_DOCUMENTS_DIR=$out/$docs")
    fi
    ui_step "$name" run timeout -k 10 "$UI_T" "${envs[@]}" "${args[@]}" > "$out/run_${report%.json}.log" 2>&1 < /dev/null || true
  fi
  # CI diagnosis (desktop run 44217373711, same check in install_test.ps1): a ui-script that ends without its report is
  # named right after its own step, with its own log tail
  if [ ! -e "$out/$report" ]; then
    echo "MISSING ui-script $name ended without its report $report; log tail: $(tail -n 15 "$out/run_${report%.json}.log" 2>/dev/null | tr '\n' '|')" | tee -a "$out/steps_missing.log" >&2
  fi
  [ "$cfrom" = - ] || cp "$out/$cfrom" "$out/$cto" 2>/dev/null || true
done 9< "$out/steps.tsv"
UI_T="$UI_T_DEFAULT"
# QUEUE Q-227 phase 2: the headless render inventory of the INSTALLED binary (no window) – the fresh sample project
# (every object drawn or explained: exit 0), the patched sheet of the step `unsupported` (two placeholders, still exit 0)
# and the same sheet with the gate's test hook (record 97 judged as not drawn: silent, exit 3); checked below
rc=0; "$bin" --render-inventory "$out/sample_fresh/Demo.PrjPcb" "$out/render_inventory.json" > "$out/render_inventory.log" 2>&1 || rc=$?
ri_codes="$rc"
rc=0; "$bin" --render-inventory "$out/sample_unsupported/Top.SchDoc" "$out/render_inventory_unsupported.json" >> "$out/render_inventory.log" 2>&1 || rc=$?
ri_codes="$ri_codes $rc"
rc=0; "$bin" --render-inventory "$out/sample_unsupported/Top.SchDoc" "$out/render_inventory_silent.json" --test-undrawn 97 >> "$out/render_inventory.log" 2>&1 || rc=$?
echo "$ri_codes $rc" > "$out/render_inventory_codes.txt"
# QUEUE Q-227 phase 5c: the same for a board – the patched board of the step `boardundrawn` (a pour without copper =
# one placeholder, one reader note, nothing silent: exit 0) and that board with the gate's test hook (tracks judged as
# not drawn: silent, exit 3); checked below
rc=0; "$bin" --render-inventory "$out/sample_boardundrawn/Demo.PcbDoc" "$out/render_inventory_board.json" >> "$out/render_inventory.log" 2>&1 || rc=$?
rib_codes="$rc"
rc=0; "$bin" --render-inventory "$out/sample_boardundrawn/Demo.PcbDoc" "$out/render_inventory_board_silent.json" --test-undrawn-kind track >> "$out/render_inventory.log" 2>&1 || rc=$?
echo "$rib_codes $rc" > "$out/render_inventory_board_codes.txt"
brand_icons="$(cd "$(dirname "$0")/../assets/brand/icons" && pwd)"
icon_hits=0; for f in $(dpkg -L tracetium | grep -E '/icons/.*\.png$'); do
  for b in 32 128 256; do cmp -s "$f" "$brand_icons/tracetium-$b.png" && icon_hits=$((icon_hits+1)); done
done; echo $icon_hits > "$out/brand_icons.txt"
libs_changed=0; for f in Sample.SchLib Sample.PcbLib; do cmp -s "$out/sample_fresh/$f" "$out/sample_lib/$f" || libs_changed=$((libs_changed+1)); done; echo $libs_changed > "$out/libs_changed.txt"
if cmp -s "$out/sample_fresh/Top.SchDoc" "$out/sample_edit/Top.SchDoc"; then echo same > "$out/edit_saved.txt"; else echo changed > "$out/edit_saved.txt"; fi
# QUEUE Q-112: the installed desktop entry registers the tracetium:// scheme (packager deep-link-protocols) and passes
# the link (%U) – read before the uninstall
if grep -q 'x-scheme-handler/tracetium' /usr/share/applications/tracetium.desktop 2>/dev/null && grep -q '^Exec=.*%U' /usr/share/applications/tracetium.desktop; then echo yes > "$out/deeplink_desktop.txt"; else echo no > "$out/deeplink_desktop.txt"; fi
before=$(app_pids)
$SUDO timeout -k 10 "$INST_T" dpkg -r tracetium > "$out/uninstall.log" 2>&1
sleep 2; no_app_started uninstall "$before"
if [ -n "$prev_pkg" ]; then
  echo "::warning title=installed package replaced::tracetium $prev_pkg was installed on this machine before the test; the test replaced and removed it (Q-360)" >&4
  echo "owner_install_kept: no - tracetium $prev_pkg was installed before the test and is removed now" | tee -a "$out/steps.log" > "$out/owner_install_kept.txt"
else
  echo "owner_install_kept: yes - no tracetium package was installed before the test" | tee -a "$out/steps.log" > "$out/owner_install_kept.txt"
fi
python3 - "$out/smoke.json" "$size" "$wall_ms" "$bin" "$out/smoke_project.json" "$out" > "$out/install_test.json" <<'PY'
import json, sys, os
s = json.load(open(sys.argv[1]))
sp = json.load(open(sys.argv[5]))
sheets_ok = sp.get("ok") and len(sp.get("sheets", [])) == 3 and all(x["ok"] for x in sp["sheets"])
# CI diagnosis (same as install_test.ps1): the first check that turns sheets_ok false is named (sheets_first_false)
sheets_why = []
def note_sheets(where):
    if not sheets_ok and not sheets_why:
        sheets_why.append(where)
        print("sheetsOk turned false at " + where, file=sys.stderr)
# open usability: quoted path + folder open the sample with all 3 documents; a missing path gives a sentence
oq = json.load(open(os.path.join(sys.argv[6], "smoke_open_quoted.json")))
of = json.load(open(os.path.join(sys.argv[6], "smoke_open_folder.json")))
om = json.load(open(os.path.join(sys.argv[6], "smoke_open_missing.json")))
open_ok = all(o.get("ok") and len(o.get("sheets", [])) == 3 for o in (oq, of)) \
    and str(om.get("open_error") or "").startswith("Not found:") and "os error" not in str(om.get("open_error"))
sheets_ok = sheets_ok and open_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and open_ok")
ui = json.load(open(os.path.join(sys.argv[6], "ui_script.json")))
sheets_ok = sheets_ok and ui.get("ok") is True and ui.get("steps_done") == ui.get("steps_total") and ui.get("steps_total", 0) >= 30
note_sheets("install_test.sh sheets_ok = sheets_ok and ui.get(\"ok\") is True and ui.get(\"steps_done\") == ui.get(\"steps_total\") and ui.get(\"s")
ue = json.load(open(os.path.join(sys.argv[6], "ui_script_edit.json")))
saved = open(os.path.join(sys.argv[6], "edit_saved.txt")).read().strip()
ub = json.load(open(os.path.join(sys.argv[6], "ui_script_board.json")))
sheets_ok = sheets_ok and ub.get("ok") is True and ub.get("steps_done") == ub.get("steps_total")
note_sheets("install_test.sh sheets_ok = sheets_ok and ub.get(\"ok\") is True and ub.get(\"steps_done\") == ub.get(\"steps_total\")")
ut = json.load(open(os.path.join(sys.argv[6], "ui_script_tune.json")))
sheets_ok = sheets_ok and ut.get("ok") is True and ut.get("steps_done") == ut.get("steps_total")
note_sheets("install_test.sh sheets_ok = sheets_ok and ut.get(\"ok\") is True and ut.get(\"steps_done\") == ut.get(\"steps_total\")")
us = json.load(open(os.path.join(sys.argv[6], "ui_script_start.json")))
sheets_ok = sheets_ok and us.get("ok") is True and us.get("steps_done") == us.get("steps_total")
note_sheets("install_test.sh sheets_ok = sheets_ok and us.get(\"ok\") is True and us.get(\"steps_done\") == us.get(\"steps_total\")")
# Q-356: Help › Connect an AI Assistant (MCP): both copied setup texts and the two ways to open the guide
uag = json.load(open(os.path.join(sys.argv[6], "ui_script_assistant_guide.json")))
sheets_ok = sheets_ok and uag.get("ok") is True and uag.get("steps_done") == uag.get("steps_total")
note_sheets("install_test.sh sheets_ok = sheets_ok and uag.get(\"ok\") is True and uag.get(\"steps_done\") == uag.get(\"steps_total\")")
# the welcome tour of a first start, the quick guides and the light bulb
utr = json.load(open(os.path.join(sys.argv[6], "ui_script_tour.json")))
sheets_ok = sheets_ok and utr.get("ok") is True and utr.get("steps_done") == utr.get("steps_total")
note_sheets("install_test.sh sheets_ok = sheets_ok and utr.get(\"ok\") is True and utr.get(\"steps_done\") == utr.get(\"steps_total\")")
up = json.load(open(os.path.join(sys.argv[6], "ui_script_pair.json")))
sheets_ok = sheets_ok and up.get("ok") is True and up.get("steps_done") == up.get("steps_total")
note_sheets("install_test.sh sheets_ok = sheets_ok and up.get(\"ok\") is True and up.get(\"steps_done\") == up.get(\"steps_total\")")
# Q-503: Reports › Board Information… and Net Lengths…: the CSV files of the sample board (40 x 30 mm, one via, one
# through pad, SIG = one straight track of 9.398 mm)
ubr = json.load(open(os.path.join(sys.argv[6], "ui_script_boardreports.json")))
def _report_rows(name):
    path = os.path.join(sys.argv[6], "sample_boardreports", "Project Outputs for Demo", name + ".csv")
    raw = open(path, "rb").read() if os.path.exists(path) else b""
    # a CSV for a spreadsheet starts with the UTF-8 mark; without it the rows count as missing
    return [l.split(",") for l in raw[3:].decode("utf-8").splitlines()] if raw[:3] == b"\xef\xbb\xbf" else []
_br_general = _report_rows("Board Information - Demo - General")
_br_holes = _report_rows("Board Information - Demo - Holes")
_br_nets = _report_rows("Net Lengths - Demo - Nets")
boardreports_ok = (["Board width", "40.000", "mm"] in _br_general and ["Board height", "30.000", "mm"] in _br_general
    and [r[0] for r in _br_holes[1:]] == ["0.305", "1.016"] and [r[2] for r in _br_nets if r[0] == "SIG"] == ["9.398"])
# Export Excel: one sheet per table, the length of SIG is a number in it, not a text
def _report_xlsx(name):
    path = os.path.join(sys.argv[6], "sample_boardreports", "Project Outputs for Demo", name + ".xlsx")
    if not os.path.exists(path): return [], ""
    import zipfile
    z = zipfile.ZipFile(path)
    return [n for n in z.namelist() if n.startswith("xl/worksheets/sheet")], z.read("xl/worksheets/sheet1.xml").decode("utf-8")
boardreports_ok = (boardreports_ok and len(_report_xlsx("Board Information - Demo")[0]) == 6 and len(_report_xlsx("Net Lengths - Demo")[0]) == 3
    and "<v>9.398</v>" in _report_xlsx("Net Lengths - Demo")[1])
sheets_ok = sheets_ok and ubr.get("ok") is True and ubr.get("steps_done") == ubr.get("steps_total") and boardreports_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and ubr.get(\"ok\") is True and ubr.get(\"steps_done\") == ubr.get(\"steps_total\") and boardreports_ok")
ul = json.load(open(os.path.join(sys.argv[6], "ui_script_library.json")))
libs_changed = int(open(os.path.join(sys.argv[6], "libs_changed.txt")).read().strip())
sheets_ok = sheets_ok and ul.get("ok") is True and ul.get("steps_done") == ul.get("steps_total") and libs_changed == 2
note_sheets("install_test.sh sheets_ok = sheets_ok and ul.get(\"ok\") is True and ul.get(\"steps_done\") == ul.get(\"steps_total\") and libs_chan")
uy = json.load(open(os.path.join(sys.argv[6], "ui_script_layout.json")))
sheets_ok = sheets_ok and uy.get("ok") is True and uy.get("steps_done") == uy.get("steps_total")
note_sheets("install_test.sh sheets_ok = sheets_ok and uy.get(\"ok\") is True and uy.get(\"steps_done\") == uy.get(\"steps_total\")")
uz = json.load(open(os.path.join(sys.argv[6], "ui_script_zoom.json")))
sheets_ok = sheets_ok and uz.get("ok") is True and uz.get("steps_done") == uz.get("steps_total")
note_sheets("install_test.sh sheets_ok = sheets_ok and uz.get(\"ok\") is True and uz.get(\"steps_done\") == uz.get(\"steps_total\")")
un = json.load(open(os.path.join(sys.argv[6], "ui_script_entry.json")))
import re as _re
_top = open(os.path.join(sys.argv[6], "sample_entry", "Top.SchDoc"), "rb").read()
entry_saved = [m.group().decode() for m in _re.finditer(rb"\|RECORD=16[^\x00]*Name=LIN_TX[^\x00]*", _top)]
entry_ok = len(entry_saved) == 1 and "|DistanceFromTop=7|" in entry_saved[0] and "|Side=" not in entry_saved[0]
sheets_ok = sheets_ok and un.get("ok") is True and un.get("steps_done") == un.get("steps_total") and entry_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and un.get(\"ok\") is True and un.get(\"steps_done\") == un.get(\"steps_total\") and entry_ok")
uw = json.load(open(os.path.join(sys.argv[6], "ui_script_wire.json")))
_tw = open(os.path.join(sys.argv[6], "sample_wire", "Top.SchDoc"), "rb").read()
wire_saved = [m.group().decode() for m in _re.finditer(rb"\|RECORD=27\|[^\x00]*", _tw)]
wire_ok = len(wire_saved) == 1 and "|X1=300|Y1=450|X2=500|Y2=420|" in wire_saved[0]
sheets_ok = sheets_ok and uw.get("ok") is True and uw.get("steps_done") == uw.get("steps_total") and wire_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and uw.get(\"ok\") is True and uw.get(\"steps_done\") == uw.get(\"steps_total\") and wire_ok")
upn = json.load(open(os.path.join(sys.argv[6], "ui_script_pin.json")))
_tpn = open(os.path.join(sys.argv[6], "sample_pin", "Sample.SchLib"), "rb").read()
# the saved binary pin record: Name and Designator as length-prefixed strings, length 30 (× 10 mil) as i16 before them
pin_saved = [_tpn.count(b"\x03IN+\x02A1"), _tpn.count(b"\x01A\x011")]
pin_ok = pin_saved == [1, 0]
sheets_ok = sheets_ok and upn.get("ok") is True and upn.get("steps_done") == upn.get("steps_total") and pin_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and upn.get(\"ok\") is True and upn.get(\"steps_done\") == upn.get(\"steps_total\") and pin_ok")
uki = json.load(open(os.path.join(sys.argv[6], "ui_script_kinds.json")))
_tki = open(os.path.join(sys.argv[6], "sample_kinds", "Child.SchDoc"), "rb").read()
kinds_saved = [m.group().decode() + "|" for m in _re.finditer(rb"\|RECORD=(?:29|28|22|43|41)\|[^\x00]*", _tki)]
def _has(rec, *keys):
    return any(x.startswith(rec) and all(k in x for k in keys) for x in kinds_saved)
kinds_ok = (_has("|RECORD=29|", "|Location.X=300|", "|Location.Y=180|")
            and _has("|RECORD=28|", "|Location.X=600|", "|Location.Y=350|", "|Corner.X=800|", "|Corner.Y=430|")
            and _has("|RECORD=22|", "|Location.X=750|", "|Location.Y=250|")
            and _has("|RECORD=43|", "|Location.X=650|", "|Location.Y=150|")
            and _has("|RECORD=41|", "|Name=Rule|", "|Location.X=660|", "|Location.Y=170|"))
sheets_ok = sheets_ok and uki.get("ok") is True and uki.get("steps_done") == uki.get("steps_total") and kinds_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and uki.get(\"ok\") is True and uki.get(\"steps_done\") == uki.get(\"steps_total\") and kinds_")
# Q-375: a delete + File › Save, then a drag + Save keeps every other record (compared with an untouched sample)
usd = json.load(open(os.path.join(sys.argv[6], "ui_script_savedel.json")))
def _sd_recs(folder):
    _b = open(os.path.join(sys.argv[6], folder, "Child.SchDoc"), "rb").read()
    return [m.group().decode("latin-1") + "|" for m in _re.finditer(rb"\|RECORD=[^\x00]*", _b)]
_sd, _sd_ref = _sd_recs("sample_savedel"), _sd_recs("sample_savedel_ref")
_sd_want = [x.split("|")[1] for x in _sd_ref]
if "RECORD=18" in _sd_want:
    _sd_want.remove("RECORD=18")
def _sd_one(rec, *keys):
    return sum(1 for x in _sd if x.startswith(rec) and all(k in x for k in keys)) == 1
savedel_ok = (sorted(x.split("|")[1] for x in _sd) == sorted(_sd_want) and len(_sd) == len(_sd_ref) - 1
              and _sd_one("|RECORD=22|", "|Location.X=750|", "|Location.Y=250|")
              and _sd_one("|RECORD=29|", "|Location.X=300|", "|Location.Y=200|")
              and _sd_one("|RECORD=28|", "|Text=Note|", "|Location.X=600|", "|Location.Y=300|")
              and _sd_one("|RECORD=43|", "|Name=Directive|")
              and _sd_one("|RECORD=41|", "|Name=Rule|", "|OwnerIndex=13|"))
sheets_ok = sheets_ok and usd.get("ok") is True and usd.get("steps_done") == usd.get("steps_total") and savedel_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and usd.get(\"ok\") is True and usd.get(\"steps_done\") == usd.get(\"steps_total\") and savedel_ok")
# Q-548: File › Save on a board of an earlier version, opened and not edited: every patched text has its bytes again
usrp = json.load(open(os.path.join(sys.argv[6], "ui_script_saverepair.json")))
_srp_hits = open(os.path.join(sys.argv[6], "patch_saverepair.txt")).read().strip()
_srp_n = open(os.path.join(sys.argv[6], "sample_saverepair", "Demo.PcbDoc"), "rb").read().count(b"\0\0\0\x80" * 2)
saverepair_ok = _srp_hits == "1 1 1 1" and _srp_n == 4 and usrp.get("ok") is True and usrp.get("steps_done") == usrp.get("steps_total")
print("Q-548 saverepair", saverepair_ok, "patch hits", _srp_hits, "texts", _srp_n, file=sys.stderr)
sheets_ok = sheets_ok and saverepair_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and saverepair_ok")
# Q-235: the preset -5 points down, the smallest sheet symbol keeps its first corner, Space turned the sample's symbol
upsh = json.load(open(os.path.join(sys.argv[6], "ui_script_portsheet.json")))
_pt = open(os.path.join(sys.argv[6], "sample_portsheet", "Top.SchDoc"), "rb").read()
_pt = [m.group().decode("latin-1") + "|" for m in _re.finditer(rb"\|RECORD=[^\x00]*", _pt)]
def _pt_one(rec, *keys):
    return sum(1 for x in _pt if x.startswith(rec) and all(k in x for k in keys)) == 1
portsheet_ok = (_pt_one("|RECORD=17|", "|Text=-5|", "|Style=2|", "|Orientation=3|")
                and _pt_one("|RECORD=15|", "|Location.X=600|", "|Location.Y=350|", "|XSize=10|", "|YSize=10|")
                and _pt_one("|RECORD=15|", "|XSize=100|", "|YSize=200|")
                and _pt_one("|RECORD=16|", "|Name=IN_POS|", "|Side=3|", "|DistanceFromTop=8|")
                and _pt_one("|RECORD=16|", "|Name=LIN_TX|", "|Side=2|", "|DistanceFromTop=2|"))
sheets_ok = sheets_ok and upsh.get("ok") is True and upsh.get("steps_done") == upsh.get("steps_total") and portsheet_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and upsh.get(\"ok\") is True and upsh.get(\"steps_done\") == upsh.get(\"steps_total\") and portsheet_ok")
# Q-362: after File › Save As the board carries its new name at once - the ODB++ job is board2.tgz, not demo.tgz
usn = json.load(open(os.path.join(sys.argv[6], "ui_script_saveasname.json")))
_sn_dir = os.path.join(sys.argv[6], "sample_saveasname", "Project Outputs for Demo", "ODB")
saveasname_ok = os.path.isfile(os.path.join(_sn_dir, "board2.tgz")) and not os.path.isfile(os.path.join(_sn_dir, "demo.tgz"))
sheets_ok = sheets_ok and usn.get("ok") is True and usn.get("steps_done") == usn.get("steps_total") and saveasname_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and usn.get(\"ok\") is True and usn.get(\"steps_done\") == usn.get(\"steps_total\") and saveasname_ok")
urel = json.load(open(os.path.join(sys.argv[6], "ui_script_release.json")))
_rdir = os.path.join(sys.argv[6], "sample_release", "Releases")
_rman = open(os.path.join(_rdir, "Demo_A", "manifest.json")).read() if os.path.isfile(os.path.join(_rdir, "Demo_A", "manifest.json")) else ""
release_ok = (os.path.isfile(os.path.join(_rdir, "Demo_A.zip")) and all(k in _rman for k in ("sources/Demo.PrjPcb", "outputs/Gerber/", "outputs/IPC-2581/", "outputs/BOM/", "checks/validate.txt")))
sheets_ok = sheets_ok and urel.get("ok") is True and urel.get("steps_done") == urel.get("steps_total") and release_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and urel.get(\"ok\") is True and urel.get(\"steps_done\") == urel.get(\"steps_total\") and rel")
uoj = json.load(open(os.path.join(sys.argv[6], "ui_script_outjob.json")))
_ojp = os.path.join(sys.argv[6], "sample_outjob", "Project Outputs for Demo", "OUTING_Demo_Rev_B", "Demo_Pick Place", "Demo_Generates pick and place files.csv")
_ojl = open(_ojp, encoding="utf-8", newline="").read().split("\r\n") if os.path.isfile(_ojp) else [""] * 14
outjob_ok = (_ojl[10] == "Units used: mm" and _ojl[12] == '"Designator","Comment","Footprint","Center-X(mm)","Center-Y(mm)","Layer","Rotation"'
             and any(l.startswith('"R1",') for l in _ojl)
             and os.path.isfile(_ojp[:-4] + ".txt") and any(l.startswith("R1 ") for l in open(_ojp[:-4] + ".txt", encoding="utf-8"))
             and os.path.isfile(os.path.join(sys.argv[6], "sample_outjob", "Project Outputs for Demo", "OUTING_Demo_Rev_B", "Demo_BOM", "Demo_Bill of Materials.xlsx"))
             and os.path.isfile(os.path.join(sys.argv[6], "sample_outjob", "Project Outputs for Demo", "OUTING_Demo_Rev_B", "Demo_GerberX2", "Demo_Gerber X2 Files_Copper_Signal_Top.gbr")))
sheets_ok = sheets_ok and uoj.get("ok") is True and uoj.get("steps_done") == uoj.get("steps_total") and outjob_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and uoj.get(\"ok\") is True and uoj.get(\"steps_done\") == uoj.get(\"steps_total\") and outjob")
ubs = json.load(open(os.path.join(sys.argv[6], "ui_script_bus.json")))
_tb = open(os.path.join(sys.argv[6], "sample_bus", "Top.SchDoc"), "rb").read()
bus_saved = [m.group().decode() for m in _re.finditer(rb"\|RECORD=26\|[^\x00]*", _tb)]
bentry_saved = [m.group().decode() for m in _re.finditer(rb"\|RECORD=37\|[^\x00]*", _tb)]
bus_ok = (len(bus_saved) == 1 and "|X1=500|Y1=400|X2=700|Y2=400|X3=700|Y3=500|" in bus_saved[0] + "|"
          and len(bentry_saved) == 1 and all(x in bentry_saved[0] + "|" for x in ("|Location.X=550|", "|Location.Y=400|", "|Corner.X=560|", "|Corner.Y=410|")))
urs = json.load(open(os.path.join(sys.argv[6], "ui_script_repour_sel.json")))
repsel_ok = open(os.path.join(sys.argv[6], "sample_repsel", "Demo.PcbDoc"), "rb").read() != open(os.path.join(sys.argv[6], "sample_fresh", "Demo.PcbDoc"), "rb").read()
sheets_ok = sheets_ok and urs.get("ok") is True and urs.get("steps_done") == urs.get("steps_total") and repsel_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and urs.get(\"ok\") is True and urs.get(\"steps_done\") == urs.get(\"steps_total\") and repsel")
uar = json.load(open(os.path.join(sys.argv[6], "ui_script_arc.json")))
_ta = open(os.path.join(sys.argv[6], "sample_arc", "Demo.PcbDoc"), "rb").read()
_ta0 = open(os.path.join(sys.argv[6], "sample_fresh", "Demo.PcbDoc"), "rb").read()
_arcs6 = "Arcs6".encode("utf-16-le")
arc_ok = (_arcs6 in _ta) and (_arcs6 not in _ta0)
sheets_ok = sheets_ok and uar.get("ok") is True and uar.get("steps_done") == uar.get("steps_total") and arc_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and uar.get(\"ok\") is True and uar.get(\"steps_done\") == uar.get(\"steps_total\") and arc_ok")
ufl = json.load(open(os.path.join(sys.argv[6], "ui_script_flip.json")))
_tf = open(os.path.join(sys.argv[6], "sample_flip", "Demo.PcbDoc"), "rb").read()
_tf0 = open(os.path.join(sys.argv[6], "sample_fresh", "Demo.PcbDoc"), "rb").read()
flip_saved = [_tf0.count(b"|LAYER=BOTTOM|"), _tf.count(b"|LAYER=BOTTOM|")]
flip_ok = flip_saved[1] == flip_saved[0] + 1
sheets_ok = sheets_ok and ufl.get("ok") is True and ufl.get("steps_done") == ufl.get("steps_total") and flip_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and ufl.get(\"ok\") is True and ufl.get(\"steps_done\") == ufl.get(\"steps_total\") and flip_o")
# Edit › Move › Flip Selection: the locked R1 is on the bottom and still locked
ufs = json.load(open(os.path.join(sys.argv[6], "ui_script_flipsel.json")))
_tfs = open(os.path.join(sys.argv[6], "sample_flipsel", "Demo.PcbDoc"), "rb").read()
flipsel_saved = [_tfs.count(b"|LAYER=BOTTOM|") - _tf0.count(b"|LAYER=BOTTOM|"), _tfs.count(b"|LOCKED=TRUE") - _tf0.count(b"|LOCKED=TRUE")]
flipsel_ok = ufs.get("ok") is True and ufs.get("steps_done") == ufs.get("steps_total") and flipsel_saved == [1, 1]
print("flipsel", ufs.get("ok"), f'{ufs.get("steps_done")}/{ufs.get("steps_total")}', "saved", flipsel_saved, file=sys.stderr)
sheets_ok = sheets_ok and flipsel_ok
note_sheets("flipsel: the ui-script or the saved side and lock of R1")
sheets_ok = sheets_ok and ubs.get("ok") is True and ubs.get("steps_done") == ubs.get("steps_total") and bus_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and ubs.get(\"ok\") is True and ubs.get(\"steps_done\") == ubs.get(\"steps_total\") and bus_ok")
uks = json.load(open(os.path.join(sys.argv[6], "ui_script_keys.json")))
_tk = open(os.path.join(sys.argv[6], "sample_keys", "Top.SchDoc"), "rb").read()
keys_saved = [m.group().decode() for m in _re.finditer(rb"\|RECORD=(?:4|22|15|32|33)\|[^\x00]*", _tk)]
keys_ok = (any("|Location.X=600|" in x + "|" and "|Text=Text|" in x + "|" for x in keys_saved if x.startswith("|RECORD=4|"))
           and any("|Location.X=700|" in x + "|" and "|Symbol=Checkbox|" in x + "|" for x in keys_saved if x.startswith("|RECORD=22|"))
           and any(all(k in x + "|" for k in ("|Location.X=500|", "|Location.Y=350|", "|XSize=200|", "|YSize=100|")) for x in keys_saved if x.startswith("|RECORD=15|"))
           and any("|Location.X=500|" in x + "|" and "|Location.Y=360|" in x + "|" for x in keys_saved if x.startswith("|RECORD=32|"))
           and any(_re.search(r"\|Text=Sheet\d+\.SchDoc\|", x + "|") for x in keys_saved if x.startswith("|RECORD=33|")))
sheets_ok = sheets_ok and uks.get("ok") is True and uks.get("steps_done") == uks.get("steps_total") and keys_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and uks.get(\"ok\") is True and uks.get(\"steps_done\") == uks.get(\"steps_total\") and keys_o")
sheets_ok = sheets_ok and ue.get("ok") is True and ue.get("steps_done") == ue.get("steps_total") and saved == "changed"
note_sheets("install_test.sh sheets_ok = sheets_ok and ue.get(\"ok\") is True and ue.get(\"steps_done\") == ue.get(\"steps_total\") and saved == ")
# R1 layers: the board tab shows its layer tabs (Top Layer + Multi-Layer on the sample board), Top Layer active
board = [x for x in sp.get("sheets", []) if x["doc"].lower().endswith(".pcbdoc")]
# R2: the installed binary moves a sheet symbol like a mouse drag (one undo step "Move") and saves the sheet
sheets_ok = sheets_ok and (sp.get("edit") or {}).get("ok") is True and sp["edit"].get("undo_label") == "Move"
note_sheets("install_test.sh sheets_ok = sheets_ok and (sp.get(\"edit\") or {}).get(\"ok\") is True and sp[\"edit\"].get(\"undo_label\") == \"Move\"")
# R2: Project › Validate PCB Project on demand (netlist + ERC) in the installed binary
sheets_ok = sheets_ok and str(sp["edit"].get("validate", "")).startswith("Validate Demo: 2 sheets")
note_sheets("install_test.sh sheets_ok = sheets_ok and str(sp[\"edit\"].get(\"validate\", \"\")).startswith(\"Validate Demo: 2 sheets\")")
# R4: Design > Netlist For Project > Protel
sheets_ok = sheets_ok and (sp["edit"].get("netlist") or {}).get("ok") is True
note_sheets("install_test.sh sheets_ok = sheets_ok and (sp[\"edit\"].get(\"netlist\") or {}).get(\"ok\") is True")
# R4: File > Smart PDF (2 sheets + board pages)
sheets_ok = sheets_ok and (sp["edit"].get("smart_pdf") or {}).get("ok") is True and sp["edit"]["smart_pdf"].get("pages", 0) >= 4
note_sheets("install_test.sh sheets_ok = sheets_ok and (sp[\"edit\"].get(\"smart_pdf\") or {}).get(\"ok\") is True and sp[\"edit\"][\"smart_pdf\"].ge")
# R5: the sample schematic library opens (1 component, 2 pins)
sheets_ok = sheets_ok and (sp["edit"].get("library") or {}).get("components") == 1 and sp["edit"]["library"].get("pins") == 2
note_sheets("install_test.sh sheets_ok = sheets_ok and (sp[\"edit\"].get(\"library\") or {}).get(\"components\") == 1 and sp[\"edit\"][\"library\"].g")
# R5: the sample footprint library opens (1 footprint, 2 pads)
sheets_ok = sheets_ok and sp["edit"]["library"].get("footprints") == 1 and sp["edit"]["library"].get("footprint_pads") == 2
note_sheets("install_test.sh sheets_ok = sheets_ok and sp[\"edit\"][\"library\"].get(\"footprints\") == 1 and sp[\"edit\"][\"library\"].get(\"footprin")
# R4: OutJob > Generate Content (4 supported outputs of the sample OutJob)
sheets_ok = sheets_ok and (sp["edit"].get("outjob") or {}).get("files", 0) >= 15 and " 5 outputs generated" in sp["edit"]["outjob"].get("line", "")
note_sheets("install_test.sh sheets_ok = sheets_ok and (sp[\"edit\"].get(\"outjob\") or {}).get(\"files\", 0) >= 15 and \" 5 outputs generated\" in")
# R2: X mirror + Save in the installed binary
sheets_ok = sheets_ok and (sp["edit"].get("mirror") or {}).get("ok") is True
note_sheets("install_test.sh sheets_ok = sheets_ok and (sp[\"edit\"].get(\"mirror\") or {}).get(\"ok\") is True")
# R3: Tools › Design Rule Check on demand in the installed binary
sheets_ok = sheets_ok and str(sp["edit"].get("drc", "")).startswith("Design Rule Check Demo.PcbDoc:")
note_sheets("install_test.sh sheets_ok = sheets_ok and str(sp[\"edit\"].get(\"drc\", \"\")).startswith(\"Design Rule Check Demo.PcbDoc:\")")
# R3: board move (drag) + File › Save through the PcbDoc writer in the installed binary
sheets_ok = sheets_ok and (sp["edit"].get("board_move") or {}).get("ok") is True and sp["edit"]["board_move"].get("undo_label") == "Move"
note_sheets("install_test.sh sheets_ok = sheets_ok and (sp[\"edit\"].get(\"board_move\") or {}).get(\"ok\") is True and sp[\"edit\"][\"board_move\"].")
# R3: Interactive Routing core (tr-route) + Save in the installed binary
sheets_ok = sheets_ok and (sp["edit"].get("route") or {}).get("ok") is True
note_sheets("install_test.sh sheets_ok = sheets_ok and (sp[\"edit\"].get(\"route\") or {}).get(\"ok\") is True")
# R3 writer v1: Place > Track / Via + Delete + Save in the installed binary (2 tracks + 1 via in the re-read file)
bp = sp["edit"].get("board_place") or {}
sheets_ok = sheets_ok and bp.get("ok") is True and bp.get("tracks_added") == 2 and bp.get("vias_added") == 1
note_sheets("install_test.sh sheets_ok = sheets_ok and bp.get(\"ok\") is True and bp.get(\"tracks_added\") == 2 and bp.get(\"vias_added\") == 1")
# R3 polygon pour: Tools > Polygon Pours > Repour All + Save (PcbDoc writer v2) in the installed binary
rp = sp["edit"].get("repour") or {}
sheets_ok = sheets_ok and rp.get("ok") is True and rp.get("regions_in_file", 0) >= 1 and str(rp.get("message", "")).startswith("Repour All Demo.PcbDoc: 1 polygon(s) poured")
note_sheets("install_test.sh sheets_ok = sheets_ok and rp.get(\"ok\") is True and rp.get(\"regions_in_file\", 0) >= 1 and str(rp.get(\"message\",")
# R5: library component edit (Edit Component, pin drag, Save -> SchLib writer) in the installed binary
sheets_ok = sheets_ok and (sp["edit"].get("lib_edit") or {}).get("ok") is True
note_sheets("install_test.sh sheets_ok = sheets_ok and (sp[\"edit\"].get(\"lib_edit\") or {}).get(\"ok\") is True")
sheets_ok = sheets_ok and (sp["edit"].get("lib_add_delete") or {}).get("ok") is True
note_sheets("install_test.sh sheets_ok = sheets_ok and (sp[\"edit\"].get(\"lib_add_delete\") or {}).get(\"ok\") is True")
sheets_ok = sheets_ok and (sp["edit"].get("footprint_edit") or {}).get("ok") is True
note_sheets("install_test.sh sheets_ok = sheets_ok and (sp[\"edit\"].get(\"footprint_edit\") or {}).get(\"ok\") is True")
sheets_ok = sheets_ok and (sp["edit"].get("footprint_add_delete") or {}).get("ok") is True
note_sheets("install_test.sh sheets_ok = sheets_ok and (sp[\"edit\"].get(\"footprint_add_delete\") or {}).get(\"ok\") is True")
# R3: Design > Layer Stack Manager / Rules open on the board
sheets_ok = sheets_ok and (sp["edit"].get("design") or {}).get("stack_entries", 0) >= 3
note_sheets("install_test.sh sheets_ok = sheets_ok and (sp[\"edit\"].get(\"design\") or {}).get(\"stack_entries\", 0) >= 3")
# owner click-test #4 items 1 + 2: the props script saved R7 at Location.X=320 (3200 mil) and a new Parameter1
upr = json.load(open(os.path.join(sys.argv[6], "ui_script_props.json")))
_tp = open(os.path.join(sys.argv[6], "sample_props", "Child.SchDoc"), "rb").read()
props_saved = [m.group().decode() for m in _re.finditer(rb"\|RECORD=(?:1|34|41)\|[^\x00]*", _tp)]
props_ok = (any("|Location.X=320|" in x + "|" for x in props_saved if x.startswith("|RECORD=1|"))
            and any("|Text=R7|" in x + "|" for x in props_saved if x.startswith("|RECORD=34|"))
            and any("|Name=Parameter1|" in x + "|" for x in props_saved if x.startswith("|RECORD=41|")))
sheets_ok = sheets_ok and upr.get("ok") is True and upr.get("steps_done") == upr.get("steps_total") and props_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and upr.get(\"ok\") is True and upr.get(\"steps_done\") == upr.get(\"steps_total\") and props_")
# board Properties: the bprops script saved the track at 0.5 mm (196850 × 1e-4 mil), the via at 1.2 mm, R1 at X=700mil
import struct as _st
ubp = json.load(open(os.path.join(sys.argv[6], "ui_script_bprops.json")))
_tb = open(os.path.join(sys.argv[6], "sample_bprops", "Demo.PcbDoc"), "rb").read()
bprops_saved = [_tb.count(b"|X=700mil|"), _tb.count(_st.pack("<5i", 6300000, 6000000, 10000000, 6000000, 196850)),
                _tb.count(_st.pack("<4i", 10000000, 6000000, 472441, 120000)),
                # writer v4: designator R1 → R7, comment 10k → 4k7 (Texts6 string blocks: length byte + Latin-1)
                _tb.count(b"\x02R7"), _tb.count(b"\x034k7"), _tb.count(b"\x02R1"),
                # typed rotation 30 (not a 90° step)
                _tb.count(b"|ROTATION= 3.00000000000000E+0001|"),
                # the designator string moved on its own to X = 30 mm (with its height: the record repeats the place)
                _tb.count(_st.pack("<3i", 11811024, 6346410, 400000))]
bprops_ok = bprops_saved == [1, 1, 1, 1, 1, 0, 1, 1]
sheets_ok = sheets_ok and ubp.get("ok") is True and ubp.get("steps_done") == ubp.get("steps_total") and bprops_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and ubp.get(\"ok\") is True and ubp.get(\"steps_done\") == ubp.get(\"steps_total\") and bprops")
# R3 locked free pad: the TH pad at (300,900) mil (geometry block: layer 74, flags u16, 10 bytes, x / y i32 in
# 1e-4 mil) saved with the head lock bit 0x0004 CLEAR, still at its place
ulp2 = json.load(open(os.path.join(sys.argv[6], "ui_script_lockpad.json")))
_tp = open(os.path.join(sys.argv[6], "sample_lockpad", "Demo.PcbDoc"), "rb").read()
_mp = [m.group(1) for m in _re.finditer(rb"\x4a(..).{10}" + _st.pack("<2i", 3000000, 9000000), _tp, _re.S)]
lockpad_saved = [len(_mp)] + [_st.unpack("<H", f)[0] & 0x0004 for f in _mp]
lockpad_ok = lockpad_saved == [1, 0]
sheets_ok = sheets_ok and ulp2.get("ok") is True and ulp2.get("steps_done") == ulp2.get("steps_total") and lockpad_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and ulp2.get(\"ok\") is True and ulp2.get(\"steps_done\") == ulp2.get(\"steps_total\") and loc")
# R3 / W97 Ctrl+arrow: R1 saved at X = 600 mil + 1.1 mm (Ctrl+Right 0.1 mm + Ctrl+Shift+Right 1 mm), Y unchanged
import re as _re2
unu = json.load(open(os.path.join(sys.argv[6], "ui_script_nudge.json")))
_tn = open(os.path.join(sys.argv[6], "sample_nudge", "Demo.PcbDoc"), "rb").read()
_rn = [r for r in _tn.split(b"|LAYER=") if b"SOURCEDESIGNATOR=R1|" in r]
_xn = [float(m.group(1)) for r in _rn for m in [_re2.search(rb"\|X=([0-9.]+)mil\|", b"|" + r)] if m]
_yn = [float(m.group(1)) for r in _rn for m in [_re2.search(rb"\|Y=([0-9.]+)mil\|", b"|" + r)] if m]
nudge_saved = {"r1_records": len(_rn), "x_mil": _xn, "y_mil": _yn}
nudge_ok = len(_rn) == 1 and len(_xn) == 1 and abs(_xn[0] - (600 + 1.1 / 0.0254)) < 0.01 and _yn == [600.0]
sheets_ok = sheets_ok and unu.get("ok") is True and unu.get("steps_done") == unu.get("steps_total") and nudge_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and unu.get(\"ok\") is True and unu.get(\"steps_done\") == unu.get(\"steps_total\") and nudge_")
# R3 locked: R1's record saved with LOCKED=TRUE (the board record keeps LOCKED=FALSE) and no longer at X=600mil
ulk = json.load(open(os.path.join(sys.argv[6], "ui_script_locked.json")))
_tl = open(os.path.join(sys.argv[6], "sample_locked", "Demo.PcbDoc"), "rb").read()
_r1 = [r for r in _tl.split(b"|LAYER=") if b"SOURCEDESIGNATOR=R1|" in r]
locked_saved = [len(_r1), sum(b"LOCKED=TRUE" in r for r in _r1), sum(b"|X=600mil|" in b"|LAYER=" + r for r in _r1)]
locked_ok = locked_saved == [1, 1, 0]
sheets_ok = sheets_ok and ulk.get("ok") is True and ulk.get("steps_done") == ulk.get("steps_total") and locked_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and ulk.get(\"ok\") is True and ulk.get(\"steps_done\") == ulk.get(\"steps_total\") and locked")
# R3 locked primitives: the free track (x 630 → 1000 mil, RefEDA units 1/10000 mil) saved moved off y = 600 mil with
# the head lock bit 0x0004 CLEAR (flags u16 at record body + 1 = 12 bytes before x1); the via keeps its bit set
ulp = json.load(open(os.path.join(sys.argv[6], "ui_script_lockprim.json")))
_tp = open(os.path.join(sys.argv[6], "sample_lockprim", "Demo.PcbDoc"), "rb").read()
_hits = [m.start() for m in _re.finditer(_re.escape(_st.pack("<i", 6300000)) + b"(....)" + _re.escape(_st.pack("<i", 10000000)) + b"\\1", _tp, _re.S)]
_fl = [_st.unpack_from("<H", _tp, h - 12)[0] for h in _hits]
_ys = [_st.unpack_from("<i", _tp, h + 4)[0] for h in _hits]
lockprim_saved = [len(_hits), sum(f & 4 == 0 for f in _fl), sum(y != 6000000 for y in _ys)]
lockprim_ok = lockprim_saved == [1, 1, 1]
sheets_ok = sheets_ok and ulp.get("ok") is True and ulp.get("steps_done") == ulp.get("steps_total") and lockprim_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and ulp.get(\"ok\") is True and ulp.get(\"steps_done\") == ulp.get(\"steps_total\") and lockpr")
# gap 7 board clipboard: the saved board holds 3 free tracks of the sample track's shape (dx 370 mil, horizontal):
# the original at y 600 mil, the pasted one ~5 mm above it and the Edit › Paste copy 1 mm right / 1 mm down of that
ubc = json.load(open(os.path.join(sys.argv[6], "ui_script_boardclip.json")))
_bc = open(os.path.join(sys.argv[6], "sample_boardclip", "Demo.PcbDoc"), "rb").read()
_bc_t = sorted({_st.unpack_from("<4i", _bc, m.start()) for m in _re.finditer(b"(?=(....)(....)(....)\\2)", _bc, _re.S)})
_bc_t = [t for t in _bc_t if t[2] - t[0] == 3700000 and 0 < t[1] < 200000000]
boardclip_saved = sorted(round(t[1] / 10000) for t in _bc_t)
boardclip_ok = len(boardclip_saved) == 3 and boardclip_saved[0] == 600 and abs(boardclip_saved[2] - 797) <= 4 and abs(boardclip_saved[1] - 758) <= 4
sheets_ok = sheets_ok and ubc.get("ok") is True and ubc.get("steps_done") == ubc.get("steps_total") and boardclip_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and ubc.get(\"ok\") is True and ubc.get(\"steps_done\") == ubc.get(\"steps_total\") and boardc")
# gap 8 Place › Fill: the saved board holds the two placed fills (body corner1 x/y, corner2 x/y as consecutive i32,
# 1e-4 mil) near (250,1000)-(450,1100) and (700,1000)-(800,1100) mil – clicks land on the 0.1 mm grid, so within
# 0.1 mm (39370 units); the pasted-then-deleted copy (first corner ~447 mil) is not stored
upfl = json.load(open(os.path.join(sys.argv[6], "ui_script_placefill.json")))
_pfl = open(os.path.join(sys.argv[6], "sample_placefill", "Demo.PcbDoc"), "rb").read()
_pfl_q = [_st.unpack_from("<4i", _pfl, i) for i in range(len(_pfl) - 15)]
_pfl_near = lambda w: [q for q in _pfl_q if all(abs(a - b * 10000) <= 39370 for a, b in zip(q, w))]
placefill_found = [len(_pfl_near(w)) == 1 for w in ((250, 1000, 450, 1100), (700, 1000, 800, 1100))]
placefill_ok = placefill_found == [True, True] and not _pfl_near((447, 1000, 647, 1100))
sheets_ok = sheets_ok and upfl.get("ok") is True and upfl.get("steps_done") == upfl.get("steps_total") and placefill_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and upfl.get(\"ok\") is True and upfl.get(\"steps_done\") == upfl.get(\"steps_total\") and pla")
# gap 8 Place › String: the saved board holds exactly two 8-bit "String" texts (Texts6 string block u8 6 + "String")
upst = json.load(open(os.path.join(sys.argv[6], "ui_script_placestring.json")))
_pst = open(os.path.join(sys.argv[6], "sample_placestring", "Demo.PcbDoc"), "rb").read()
placestring_saved = _pst.count(b"\x06String")
placestring_ok = placestring_saved == 2
sheets_ok = sheets_ok and upst.get("ok") is True and upst.get("steps_done") == upst.get("steps_total") and placestring_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and upst.get(\"ok\") is True and upst.get(\"steps_done\") == upst.get(\"steps_total\") and pla")
# gap 8 Place › Solid Region: two free copper regions in BOTH region streams (props "KIND=0|SUBPOLYINDEX=-1" 4 times –
# the sample's pour fill record has SUBPOLYINDEX=0 – and once more in the sample's board region record, Q-043: 5 in
# the file), the first square's corner (250,1100) mil stored as an i32 pair
# (shape-based vertex, within 0.1 mm), the pasted-then-deleted copy (~644,1100) not stored
uprg = json.load(open(os.path.join(sys.argv[6], "ui_script_placeregion.json")))
_prg = open(os.path.join(sys.argv[6], "sample_placeregion", "Demo.PcbDoc"), "rb").read()
_prg_q = [_st.unpack_from("<2i", _prg, i) for i in range(len(_prg) - 7)]
_prg_near = lambda w: sum(1 for q in _prg_q if all(abs(a - b * 10000) <= 39370 for a, b in zip(q, w)))
placeregion_saved = [_prg.count(b"KIND=0|SUBPOLYINDEX=-1"), _prg_near((250, 1100)), _prg_near((644, 1100))]
placeregion_ok = placeregion_saved[0] == 5 and placeregion_saved[1] >= 1 and placeregion_saved[2] == 0
sheets_ok = sheets_ok and uprg.get("ok") is True and uprg.get("steps_done") == uprg.get("steps_total") and placeregion_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and uprg.get(\"ok\") is True and uprg.get(\"steps_done\") == uprg.get(\"steps_total\") and pla")
# Q-236 step 2 (D-129): the editor beta notice once per project session (Messages row + canvas Dismiss), ui-script only
uebeta = json.load(open(os.path.join(sys.argv[6], "ui_script_editorbeta.json")))
sheets_ok = sheets_ok and uebeta.get("ok") is True and uebeta.get("steps_done") == uebeta.get("steps_total")
note_sheets("install_test.sh sheets_ok = sheets_ok and uebeta.get(\"ok\") is True and uebeta.get(\"steps_done\") == uebeta.get(\"steps_total\")")
# Q-310 step 3: the beta notice in a narrow window, ui-script only
ubnar = json.load(open(os.path.join(sys.argv[6], "ui_script_betanarrow.json")))
sheets_ok = sheets_ok and ubnar.get("ok") is True and ubnar.get("steps_done") == ubnar.get("steps_total")
note_sheets("install_test.sh Q-310 betanarrow")
# Q-143 Properties › Kind Cavity + Cavity Height 0.254mm: the region saved as KIND=4 with CAVITYHEIGHT=10mil in both
# region streams (Regions6 + ShapeBasedRegions6), RefEDA 26 measured (refeda-session Item 6h)
ucav = json.load(open(os.path.join(sys.argv[6], "ui_script_cavity.json")))
_cav = open(os.path.join(sys.argv[6], "sample_cavity", "Demo.PcbDoc"), "rb").read()
cavity_saved = [_cav.count(b"|KIND=4|"), _cav.count(b"|CAVITYHEIGHT=10mil")]
cavity_ok = cavity_saved == [2, 2]
sheets_ok = sheets_ok and ucav.get("ok") is True and ucav.get("steps_done") == ucav.get("steps_total") and cavity_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and ucav.get(\"ok\") is True and ucav.get(\"steps_done\") == ucav.get(\"steps_total\") and cav")
# gap 8 Place › Polygon Pour: three Polygons6 records (the sample's GND pour + 2 new), the no-net pour named
# NONET_L01_P000 and the netted one "<net>_L01_P000", fill records of the new netted pour in both region streams
# (props "SUBPOLYINDEX=0": the sample's stale pour fill twice + at least one new shape twice)
uppl = json.load(open(os.path.join(sys.argv[6], "ui_script_placepolygon.json")))
_ppl = open(os.path.join(sys.argv[6], "sample_placepolygon", "Demo.PcbDoc"), "rb").read()
placepolygon_saved = [_ppl.count(b"POLYGONTYPE=Polygon"), _ppl.count(b"_L01_P000|"), b"NAME=NONET_L01_P000|" in _ppl, _ppl.count(b"SUBPOLYINDEX=0")]
placepolygon_ok = placepolygon_saved[0] == 3 and placepolygon_saved[1] == 2 and placepolygon_saved[2] and placepolygon_saved[3] >= 4
sheets_ok = sheets_ok and uppl.get("ok") is True and uppl.get("steps_done") == uppl.get("steps_total") and placepolygon_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and uppl.get(\"ok\") is True and uppl.get(\"steps_done\") == uppl.get(\"steps_total\") and pla")
# pouredit: 5 corners (VX5 = the repeated first one, no VX6), ONE arc edge (KIND4=1, Incurvate on the left edge), the
# bottom edge moved to y = 6.7 mm (263.7795 mil), the corner of the broken top edge at (13.3, 21.6) mm.
# pourprops: the keys typed in Properties – NAME, REMOVEDEAD, REMOVENECKS + NECKWIDTHTHRESHOLD (0.2 mm typed, then Q-099
# Obey Rules: the Width rule's 10 mil + NECKWIDTHFROMRULE=TRUE), POUROVER=FALSE + POUROVERSTYLE=0 (Q-121: Don't Pour
# Over Same Net Objects, the value measured in RefEDA, N-051), REMOVEISLANDSBYAREA
# + AREATHRESHOLD (0.5 mm²), ARCRESOLUTION (0.02 mm), the first corner's X = 5 mm, the net of index 2 (DP_P, given
# back by Assign Net… + a click on the pad), TRACKWIDTH 10 mil (typed while the pour was hatched), HATCHSTYLE Solid and
# SHELVED FALSE (hatched / outline only and Shelve taken back), IGNOREVIOLATIONS, LOCKED (the
# key sits before POLYGONTYPE: counted in the file), no AUTONAME (Auto Naming switched off).
def _q43_pour(folder):
    data = open(os.path.join(sys.argv[6], folder, "Demo.PcbDoc"), "rb").read()
    recs = _re.findall(rb"POLYGONTYPE=Polygon[^\x00]*", data)
    return [r.decode("latin1") + "|" for r in recs]
# pourmodes: one pour per corner mode after the sample's own – corners / arc edges of each: 45° (5 / 0), 45° with arc
# (6 / 1), 90° (4 / 0), 90° with arc (5 / 1), Any Angle (3 / 0), the triangle left of the refused bow tie (3 / 0), the
# pour of Q-099 (5 / 0)
upm = json.load(open(os.path.join(sys.argv[6], "ui_script_pourmodes.json")))
_pm = _q43_pour("sample_pourmodes")
pourmodes_saved = [(len(_re.findall(r"\|VX\d+=", r)) - 1, len(_re.findall(r"\|KIND\d+=1\|", r))) for r in _pm[1:]]
# Q-099: the eighth pour (Any Angle) – corner 2 pulled onto x = 34 mm by the alignment guide (the click was at 34.15 mm),
# corner 3 placed with Ctrl at (26.03, 26.07) mm (not snapped: off the 0.1 mm grid), corner 4 placed by Enter at (26, 23) mm
_pm8 = dict(_re.findall(r"\|(V[XY]\d)=([-0-9.]+)mil", _pm[-1])) if len(_pm) == 8 else {}
_pm8f = lambda k: float(_pm8.get(k, "nan"))
pourmodes_q099 = [_pm8.get("VX2") == "1338.5827", _pm8.get("VY2") == "1023.622", abs(_pm8f("VX3") - 1024.8031) < 0.2 and abs(_pm8f("VY3") - 1026.378) < 0.2, abs(_pm8f("VX3") - 1023.622) > 0.3 and abs(_pm8f("VY3") - 1023.622) > 0.3, _pm8.get("VX4") == "1023.622" and _pm8.get("VY4") == "905.5118"]
pourmodes_ok = len(_pm) == 8 and pourmodes_saved == [(5, 0), (6, 1), (4, 0), (5, 1), (3, 0), (3, 0), (5, 0)] and pourmodes_q099 == [True] * 5
sheets_ok = sheets_ok and upm.get("ok") is True and upm.get("steps_done") == upm.get("steps_total") and pourmodes_ok
note_sheets("install_test.sh Q-043 pourmodes_ok")
upe = json.load(open(os.path.join(sys.argv[6], "ui_script_pouredit.json")))
_pe = _q43_pour("sample_pouredit")
pouredit_saved = [len(_pe)] + ([len(_re.findall(r"\|KIND\d+=1\|", _pe[-1])), "|KIND4=1|" in _pe[-1], "|VX5=" in _pe[-1], "|VX6=" not in _pe[-1], "|VY0=263.7795mil|" in _pe[-1], "|VX3=523.622mil|VY3=850.3937mil|" in _pe[-1], "|VX4=244.0945mil|" in _pe[-1]] if _pe else [])
pouredit_ok = pouredit_saved == [2, 1, True, True, True, True, True, True]
sheets_ok = sheets_ok and upe.get("ok") is True and upe.get("steps_done") == upe.get("steps_total") and pouredit_ok
note_sheets("install_test.sh Q-043 pouredit_ok")
upp = json.load(open(os.path.join(sys.argv[6], "ui_script_pourprops.json")))
_pp = _q43_pour("sample_pourprops")
_pp_keys = ["|NAME=MY_POUR|", "|REMOVEDEAD=FALSE|", "|REMOVENECKS=TRUE|", "|NECKWIDTHTHRESHOLD=10mil|NECKWIDTHFROMRULE=TRUE|POUROVERSTYLE=0|", "|POUROVER=FALSE|", "|REMOVEISLANDSBYAREA=TRUE|", "|AREATHRESHOLD=77500155000.000000|", "|ARCRESOLUTION=0.7874mil|", "|VX0=196.8504mil|", "|NET=2|", "|TRACKWIDTH=10mil|", "|HATCHSTYLE=Solid|", "|SHELVED=FALSE|", "|IGNOREVIOLATIONS=TRUE|"]
_pp_file = open(os.path.join(sys.argv[6], "sample_pourprops", "Demo.PcbDoc"), "rb").read()
pourprops_saved = [len(_pp)] + ([k for k in _pp_keys if k not in _pp[-1]] if _pp else []) + [_pp_file.count(b"|LOCKED=TRUE|POLYGONOUTLINE="), _pp_file.count(b"AUTONAME=")]
pourprops_ok = pourprops_saved == [2, 1, 0]
sheets_ok = sheets_ok and upp.get("ok") is True and upp.get("steps_done") == upp.get("steps_total") and pourprops_ok
note_sheets("install_test.sh Q-043 pourprops_ok")
# QUEUE Q-023 pourmgr: the GND pour copied + pasted (GND_BOTTOM_1), the manager put the copy first in the pour order
# (POURINDEX 0 / 1), locked the copy, set Ignore Violations on both and gave the source Auto Naming (GND_L02_P000,
# AUTONAME=TRUE); whole records (LOCKED sits before POLYGONTYPE)
upg = json.load(open(os.path.join(sys.argv[6], "ui_script_pourmgr.json")))
_pg_data = open(os.path.join(sys.argv[6], "sample_pourmgr", "Demo.PcbDoc"), "rb").read()
_pg = [r.decode("latin1") + "|" for r in _re.findall(rb"[^\x00]*POLYGONTYPE=Polygon[^\x00]*", _pg_data)]
_pg_copy = [r for r in _pg if "|NAME=GND_BOTTOM_1|" in r]
_pg_src = [r for r in _pg if "|NAME=GND_L02_P000|" in r]
pourmgr_saved = [len(_pg), len(_pg_copy), len(_pg_src)] + ([all(k in _pg_copy[0] for k in ("|POURINDEX=0|", "|LOCKED=TRUE|", "|IGNOREVIOLATIONS=TRUE|")), all(k in _pg_src[0] for k in ("|POURINDEX=1|", "|IGNOREVIOLATIONS=TRUE|", "|AUTONAME=TRUE|")) and "|LOCKED=TRUE|" not in _pg_src[0]] if _pg_copy and _pg_src else [])
pourmgr_ok = pourmgr_saved == [2, 1, 1, True, True]
sheets_ok = sheets_ok and upg.get("ok") is True and upg.get("steps_done") == upg.get("steps_total") and pourmgr_ok
note_sheets("install_test.sh Q-023 pourmgr_ok")
# QUEUE Q-043 (spec §5): the board record of the saved board holds the edited shape – the redefined corners (6.5, 2)
# and (38, 2) mm, the corner dragged to (39, 29) mm, ONE arc edge (Mitre to Arc on the corner (6.5, 28)), 5 corners
def _q43_board_record(path):
    data = open(path, "rb").read() if os.path.isfile(path) else b""
    m = _re.search(rb"KIND=Protel_Advanced_PCB[^\x00]*", data)
    return (m.group(0).decode("latin1") + "|") if m else ""
ubsh = json.load(open(os.path.join(sys.argv[6], "ui_script_boardshape.json")))
_bsh = _q43_board_record(os.path.join(sys.argv[6], "sample_boardshape", "Demo.PcbDoc"))
boardshape_saved = ["|VX0=255.9055mil|VY0=78.7402mil|" in _bsh, "|VX1=1496.063mil|VY1=78.7402mil|" in _bsh, "|VX2=1535.4331mil|VY2=1141.7323mil|" in _bsh, len(_re.findall(r"\|KIND\d+=1\|", _bsh)) == 1, "|VX5=" in _bsh, "|VX6=" not in _bsh]
boardshape_ok = boardshape_saved == [True] * 6
sheets_ok = sheets_ok and ubsh.get("ok") is True and ubsh.get("steps_done") == ubsh.get("steps_total") and boardshape_ok
note_sheets("install_test.sh Q-043 boardshape_ok")
# gap 16: Selection Filter – locked-out kinds are not selected, All - On restores (steps only)
usf = json.load(open(os.path.join(sys.argv[6], "ui_script_selfilter.json")))
sheets_ok = sheets_ok and usf.get("ok") is True and usf.get("steps_done") == usf.get("steps_total")
note_sheets("install_test.sh sheets_ok = sheets_ok and usf.get(\"ok\") is True and usf.get(\"steps_done\") == usf.get(\"steps_total\")")
# Q-025: Find Similar Objects + post-selection filter + Bring To Front – R1 (RECORD=1) is the last top-level record of the
# saved Child.SchDoc (after the directive, RECORD=43); the Selection Filter kept across a restart (Wires off after run 1)
ufsim = json.load(open(os.path.join(sys.argv[6], "ui_script_findsim.json")))
_fs = open(os.path.join(sys.argv[6], "sample_findsim", "Child.SchDoc"), "rb").read()
findsim_ok = _fs.find(b"|RECORD=1|") > _fs.find(b"|RECORD=43|") > 0
usp1 = json.load(open(os.path.join(sys.argv[6], "ui_script_selpersist1.json")))
usp2 = json.load(open(os.path.join(sys.argv[6], "ui_script_selpersist2.json")))
try:
    selpersist_ok = "Wires" in json.load(open(os.path.join(sys.argv[6], "selpersist_after1.json"))).get("sheet_off", [])
except Exception:
    selpersist_ok = False
sheets_ok = sheets_ok and findsim_ok and selpersist_ok and all(u.get("ok") is True and u.get("steps_done") == u.get("steps_total") for u in (ufsim, usp1, usp2))
note_sheets("install_test.sh Q-025 findsim / selpersist1 / selpersist2")
# Q-026: two board strings and two sheet text strings edited together in Properties – both saved with the new text
ump = json.load(open(os.path.join(sys.argv[6], "ui_script_multiprops.json")))
multiprops_saved = [open(os.path.join(sys.argv[6], "sample_multiprops", "Demo.PcbDoc"), "rb").read().count(b"MULTI-7"), open(os.path.join(sys.argv[6], "sample_multiprops", "Top.SchDoc"), "rb").read().count(b"MULTI-S")]
multiprops_ok = multiprops_saved == [2, 2]
sheets_ok = sheets_ok and multiprops_ok and ump.get("ok") is True and ump.get("steps_done") == ump.get("steps_total")
note_sheets("install_test.sh Q-026 multiprops")
# gap 17: the string placed after the Tab pause carries the text typed in Properties (REV-C) in the saved file
upt = json.load(open(os.path.join(sys.argv[6], "ui_script_placetab.json")))
placetab_ok = b"REV-C" in open(os.path.join(sys.argv[6], "sample_placetab", "Demo.PcbDoc"), "rb").read()
sheets_ok = sheets_ok and upt.get("ok") is True and upt.get("steps_done") == upt.get("steps_total") and placetab_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and upt.get(\"ok\") is True and upt.get(\"steps_done\") == upt.get(\"steps_total\") and placet")
# gap 17 slice 3: the via placed after the Tab pause has diameter 1.2 mm / hole 0.6 mm (x, y, diameter, hole in 1e-4 mil)
# and the line has width 0.5 mm (x1, y1, x2, y2, width) in the saved file
uptb = json.load(open(os.path.join(sys.argv[6], "ui_script_placetabb.json")))
_ptb = open(os.path.join(sys.argv[6], "sample_placetabb", "Demo.PcbDoc"), "rb").read()
placetabb_saved = [_ptb.count(_st.pack("<4i", 10000000, 4015748, 472441, 236220)),
                   _ptb.count(_st.pack("<5i", 2992126, 2992126, 7007874, 2992126, 196850))]
placetabb_ok = placetabb_saved == [1, 1]
sheets_ok = sheets_ok and uptb.get("ok") is True and uptb.get("steps_done") == uptb.get("steps_total") and placetabb_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and uptb.get(\"ok\") is True and uptb.get(\"steps_done\") == uptb.get(\"steps_total\") and pla")
# gap 17 slice 5: the arc placed after the Tab pause (centre 25,20 mm, radius 5 mm) has width 0.4 mm and the arc + the
# fill (5,20)-(10,25) mm sit on Mechanical 16 (layer byte 72, 13 bytes before the coordinates)
upts5 = json.load(open(os.path.join(sys.argv[6], "ui_script_placetabs.json")))
_pts5 = open(os.path.join(sys.argv[6], "sample_placetabs", "Demo.PcbDoc"), "rb").read()
_pa5 = _pts5.find(_st.pack("<3i", 9842520, 7874016, 1968504))
_pf5 = _pts5.find(_st.pack("<4i", 1968504, 7874016, 3937008, 9842520))
placetabs_saved = [_pa5 > 13 and _pts5[_pa5 - 13] == 72 and _st.unpack("<i", _pts5[_pa5 + 28:_pa5 + 32])[0] == 157480,
                   _pf5 > 13 and _pts5[_pf5 - 13] == 72]
placetabs_ok = placetabs_saved == [True, True]
sheets_ok = sheets_ok and upts5.get("ok") is True and upts5.get("steps_done") == upts5.get("steps_total") and placetabs_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and upts5.get(\"ok\") is True and upts5.get(\"steps_done\") == upts5.get(\"steps_total\") and ")
# gap 17 slice 8: the part placed at (1500,1500) mil after Space + X is turned (Orientation=1) and mirrored (IsMirrored=T)
upk = json.load(open(os.path.join(sys.argv[6], "ui_script_partkeys.json")))
_pk = open(os.path.join(sys.argv[6], "sample_partkeys", "Child.SchDoc"), "rb").read()
partkeys_saved = [r.split(b"\x00")[0] + b"|" for r in _pk.split(b"|RECORD=1|")[1:] if all(k in r.split(b"\x00")[0] + b"|" for k in (b"Location.X=150|", b"Location.Y=150|"))]
partkeys_ok = len(partkeys_saved) == 1 and b"Orientation=1|" in partkeys_saved[0] and b"IsMirrored=T|" in partkeys_saved[0]
sheets_ok = sheets_ok and upk.get("ok") is True and upk.get("steps_done") == upk.get("steps_total") and partkeys_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and upk.get(\"ok\") is True and upk.get(\"steps_done\") == upk.get(\"steps_total\") and partke")
# Q-364: a part turned 180° keeps its designator readable - saved part at 150,150 with Orientation=2, no designator at 180/270, the new one level at its automatic place, the top left corner of the body (Q-466)
upu = json.load(open(os.path.join(sys.argv[6], "ui_script_partupright.json")))
_pu = open(os.path.join(sys.argv[6], "sample_partupright", "Child.SchDoc"), "rb").read()
_pu_parts = [r.split(b"\x00")[0] + b"|" for r in _pu.split(b"|RECORD=1|")[1:] if all(k in r.split(b"\x00")[0] + b"|" for k in (b"Location.X=150|", b"Location.Y=150|"))]
_pu_desig = [r.split(b"\x00")[0] + b"|" for r in _pu.split(b"|RECORD=34|")[1:]]
# RES has no Comment in the library: the placed part has a visible one with its name, a row (100 mil) under the body
_pu_cmt = [r for r in (x.split(b"\x00")[0] + b"|" for x in _pu.split(b"|RECORD=41|")[1:]) if b"|Text=RES|Name=Comment|" in r]
partupright_ok = (len(_pu_parts) == 1 and b"Orientation=2|" in _pu_parts[0] and len(_pu_desig) >= 2
                  and not any(b"Orientation=2|" in r or b"Orientation=3|" in r for r in _pu_desig)
                  and any(b"Location.X=140|" in r and b"Location.Y=154|" in r and b"Justification=" not in r for r in _pu_desig)
                  and len(_pu_cmt) == 1 and b"|Location.X=140|Location.Y=136|" in _pu_cmt[0] and b"IsHidden=" not in _pu_cmt[0])
sheets_ok = sheets_ok and upu.get("ok") is True and upu.get("steps_done") == upu.get("steps_total") and partupright_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and upu.get(\"ok\") is True and upu.get(\"steps_done\") == upu.get(\"steps_total\") and partupright_ok")
# gap 17 slice 7: the rectangle (1500,1200)-(1900,1500) mil placed after the Tab pause is Large (LineWidth=3) and not
# filled (no IsSolid key), the line (1500,2500)-(1900,2500) mil Medium (LineWidth=2), the bus entry at (2500,1500) mil
# turned to 90 (corner 2400,1600 mil)
uptd = json.load(open(os.path.join(sys.argv[6], "ui_script_placetabd.json")))
_ptd = open(os.path.join(sys.argv[6], "sample_placetabd", "Child.SchDoc"), "rb").read()
_ptd_recs = lambda rec: [r.split(b"\x00")[0] + b"|" for r in _ptd.split(rec)[1:]]
placetabd_saved = [any(all(k in r for k in (b"Location.X=150|", b"Location.Y=120|", b"Corner.X=190|", b"Corner.Y=150|", b"LineWidth=3|")) and b"IsSolid" not in r for r in _ptd_recs(b"|RECORD=14|")),
                   any(b"|X1=150|Y1=250|X2=190|Y2=250|" in r and b"LineWidth=2|" in r for r in _ptd_recs(b"|RECORD=6|")),
                   any(all(k in r for k in (b"Location.X=250|", b"Location.Y=150|", b"Corner.X=240|", b"Corner.Y=160|")) for r in _ptd_recs(b"|RECORD=37|"))]
placetabd_ok = placetabd_saved == [True, True, True]
sheets_ok = sheets_ok and uptd.get("ok") is True and uptd.get("steps_done") == uptd.get("steps_total") and placetabd_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and uptd.get(\"ok\") is True and uptd.get(\"steps_done\") == uptd.get(\"steps_total\") and pla")
# gap 17 slice 6: the wire (1500,1500)-(1900,1500) mil placed after the Tab pause is Large (LineWidth=3), the bus
# (1500,2500)-(1900,2500) mil Smallest (LineWidth key omitted = 0), sheet symbols Power1 / Power2 with Power1.SchDoc /
# Power2.SchDoc, a text frame "Note A"
uptw = json.load(open(os.path.join(sys.argv[6], "ui_script_placetabw.json")))
_ptw = open(os.path.join(sys.argv[6], "sample_placetabw", "Child.SchDoc"), "rb").read()
_ptw_recs = lambda rec: [r.split(b"\x00")[0] + b"|" for r in _ptw.split(rec)[1:]]
placetabw_saved = [any(b"|X1=150|Y1=150|X2=190|Y2=150|" in r and b"LineWidth=3|" in r for r in _ptw_recs(b"|RECORD=27|")),
                   any(b"|X1=150|Y1=250|X2=190|Y2=250|" in r and b"LineWidth=" not in r for r in _ptw_recs(b"|RECORD=26|")),
                   all(_re.search(rb"\|Text=" + x + rb"[|\x00]", _ptw) for x in (b"Power1", b"Power2", rb"Power1\.SchDoc", rb"Power2\.SchDoc")),
                   any(b"Text=Note A|" in r for r in _ptw_recs(b"|RECORD=28|"))]
placetabw_ok = placetabw_saved == [True, True, True, True]
sheets_ok = sheets_ok and uptw.get("ok") is True and uptw.get("steps_done") == uptw.get("steps_total") and placetabw_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and uptw.get(\"ok\") is True and uptw.get(\"steps_done\") == uptw.get(\"steps_total\") and pla")
# gap 17 slice 4: the parts placed after the Tab pause carry the designators R7 / R8 in the saved sheet
uptp = json.load(open(os.path.join(sys.argv[6], "ui_script_placetabp.json")))
_ptp = open(os.path.join(sys.argv[6], "sample_placetabp", "Child.SchDoc"), "rb").read()
placetabp_ok = all(_re.search(rb"\|Text=" + x + rb"[|\x00]", _ptp) for x in (b"R7", b"R8"))
sheets_ok = sheets_ok and uptp.get("ok") is True and uptp.get("steps_done") == uptp.get("steps_total") and placetabp_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and uptp.get(\"ok\") is True and uptp.get(\"steps_done\") == uptp.get(\"steps_total\") and pla")
# gap 17 slice 2: net labels D0 + D1 (counted up) and power port 3V3 typed while paused are in the saved sheet
upts = json.load(open(os.path.join(sys.argv[6], "ui_script_placetabsch.json")))
_pts = open(os.path.join(sys.argv[6], "sample_placetabsch", "Child.SchDoc"), "rb").read()
placetabsch_ok = all(_re.search(rb"\|Text=" + x + rb"[|\x00]", _pts) for x in (b"D0", b"D1", b"3V3"))
sheets_ok = sheets_ok and upts.get("ok") is True and upts.get("steps_done") == upts.get("steps_total") and placetabsch_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and upts.get(\"ok\") is True and upts.get(\"steps_done\") == upts.get(\"steps_total\") and pla")
# QUEUE Q-010 (gap 17, the remaining tools): one junction + one No ERC marker (Suppress All off; Q-027: Symbol Thin Cross)
# placed after the paused clicks (the sample has one of each), one vertical linear dimension on the board
uptj = json.load(open(os.path.join(sys.argv[6], "ui_script_placetabj.json")))
_ptj = [m.group() + b"|" for m in _re.finditer(rb"\|RECORD=(?:29|22)\|[^\x00]*", open(os.path.join(sys.argv[6], "sample_placetabj", "Child.SchDoc"), "rb").read())]
_ptjb = open(os.path.join(sys.argv[6], "sample_placetabj", "Demo.PcbDoc"), "rb").read()
placetabj_saved = [sum(1 for r in _ptj if r.startswith(b"|RECORD=29|")),
                   sum(1 for r in _ptj if r.startswith(b"|RECORD=29|") and b"|Location.X=150|Location.Y=150|" in r),
                   sum(1 for r in _ptj if r.startswith(b"|RECORD=22|")),
                   sum(1 for r in _ptj if r.startswith(b"|RECORD=22|") and b"|Location.X=250|Location.Y=150|" in r and b"SuppressAll" not in r and b"|Symbol=Thin Cross|" in r),
                   _ptjb.count(b"|DIMENSIONKIND=1|"), _ptjb.count(b"|TEXT1ANGLE= 9.00000000000000E+0001|")]
placetabj_ok = placetabj_saved == [2, 1, 2, 1, 1, 1]
sheets_ok = sheets_ok and uptj.get("ok") is True and uptj.get("steps_done") == uptj.get("steps_total") and placetabj_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and uptj.get(\"ok\") is True and uptj.get(\"steps_done\") == uptj.get(\"steps_total\") and pla")
# QUEUE Q-010 (library editors): pins A1 / A2 with length 20 (× 10 mil, i16 before location and the length-prefixed
# name + designator), no A3, the Medium (2) line, the unfilled rectangle, footprint pad P5
uptl = json.load(open(os.path.join(sys.argv[6], "ui_script_placetabl.json")))
_ptl = open(os.path.join(sys.argv[6], "sample_placetabl", "Sample.SchLib"), "rb").read()
_ptlr = [m.group() + b"|" for m in _re.finditer(rb"\|RECORD=1[34]\|[^\x00]*", _ptl)]
placetabl_saved = [_ptl.count(b"\x14\x00\x00\x00\xe2\xff\x00\x00\x00\x00\x02A1\x02A1"),
                   _ptl.count(b"\x14\x00\x00\x00\xc4\xff\x00\x00\x00\x00\x02A2\x02A2"), _ptl.count(b"\x02A3"),
                   sum(1 for r in _ptlr if r.startswith(b"|RECORD=13|") and b"|LineWidth=2|" in r),
                   sum(1 for r in _ptlr if r.startswith(b"|RECORD=14|") and b"|Location.X=30|" in r and b"ISSOLID" not in r.upper()),
                   open(os.path.join(sys.argv[6], "sample_placetabl", "Sample.PcbLib"), "rb").read().count(b"\x02P5\x01"),
                   # Q-452: both drawn graphics are the body of the symbol
                   sum(1 for r in _ptlr if b"|ISNOTACCESIBLE=T|" in r.upper())]
placetabl_ok = placetabl_saved == [1, 1, 0, 1, 1, 1, 2]
sheets_ok = sheets_ok and uptl.get("ok") is True and uptl.get("steps_done") == uptl.get("steps_total") and placetabl_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and uptl.get(\"ok\") is True and uptl.get(\"steps_done\") == uptl.get(\"steps_total\") and pla")
# QUEUE Q-010: placement defaults survive a restart – placement.json after the first run holds SIG7, the second run
# showed it, placed net label SIG7 (saved) and stored the counted-up SIG8
upds = json.load(open(os.path.join(sys.argv[6], "ui_script_placedefsave.json")))
updl = json.load(open(os.path.join(sys.argv[6], "ui_script_placedefload.json")))
_pdf = os.path.join(sys.argv[6], "placedef_after_save.json")
_pdc = os.path.join(sys.argv[6], "placedef_cfg", "placement.json")
placedef_saved = [os.path.exists(_pdf) and json.load(open(_pdf))["sheet"]["net_label"] == "SIG7",
                  os.path.exists(_pdc) and json.load(open(_pdc))["sheet"]["net_label"] == "SIG8",
                  bool(_re.search(rb"\|RECORD=25\|[^\x00]*\|Text=SIG7[|\x00]", open(os.path.join(sys.argv[6], "sample_placedef", "Child.SchDoc"), "rb").read()))]
placedef_ok = placedef_saved == [True, True, True] and all(u.get("ok") is True and u.get("steps_done") == u.get("steps_total") for u in (upds, updl))
sheets_ok = sheets_ok and placedef_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and placedef_ok")
print("Q-010 placetabj", placetabj_saved, "placetabl", placetabl_saved, "placedef", placedef_saved, file=sys.stderr)
# QUEUE Q-011: File › New › Project… wrote sample_newproj/Alpha/Alpha.PrjPcb (empty [Design] project, no documents) and
# remembered the location (sample_newproj) in new_project_location.txt
unp = json.load(open(os.path.join(sys.argv[6], "ui_script_newproj.json")))
_npf = os.path.join(sys.argv[6], "sample_newproj", "Alpha", "Alpha.PrjPcb")
_npl = os.path.join(sys.argv[6], "newproj_cfg", "new_project_location.txt")
_npt = open(_npf, "rb").read() if os.path.isfile(_npf) else b""
newproj_saved = [_npt.startswith(b"[Design]\r\n"), b"[Document" not in _npt and _npt.endswith(b"\r\n[Configuration1]\r\nName=\r\n"),
                 os.path.isfile(_npl) and os.path.normpath(open(_npl).read().strip()) == os.path.normpath(os.path.join(sys.argv[6], "sample_newproj"))]
newproj_ok = newproj_saved == [True, True, True] and unp.get("ok") is True and unp.get("steps_done") == unp.get("steps_total")
sheets_ok = sheets_ok and newproj_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and newproj_ok")
print("Q-011 newproj", newproj_saved, file=sys.stderr)
# QUEUE Q-028: Browse… › Choose Folder picked sample_newbrowse; Create wrote sample_newbrowse/Beta/Beta.PrjPcb
unb = json.load(open(os.path.join(sys.argv[6], "ui_script_newbrowse.json")))
_nbf = os.path.join(sys.argv[6], "sample_newbrowse", "Beta", "Beta.PrjPcb")
newbrowse_saved = [os.path.isfile(_nbf) and open(_nbf, "rb").read().startswith(b"[Design]\r\n")]
newbrowse_ok = newbrowse_saved == [True] and unb.get("ok") is True and unb.get("steps_done") == unb.get("steps_total")
sheets_ok = sheets_ok and newbrowse_ok
note_sheets("install_test.sh Q-028 newbrowse_ok")
print("Q-028 newbrowse", newbrowse_saved, file=sys.stderr)
# QUEUE Q-100: the placed No ERC marker edited in Properties – sample_noercprops/Child.SchDoc holds two records 22 (the
# sample's own + the new one); exactly one has Symbol=Small Cross, and that one has no SuppressAll
unq = json.load(open(os.path.join(sys.argv[6], "ui_script_noercprops.json")))
_nqb = open(os.path.join(sys.argv[6], "sample_noercprops", "Child.SchDoc"), "rb").read()
_nqr = _re.findall(rb"\|RECORD=22\|[^\x00]*", _nqb)
_nqs = [r for r in _nqr if b"|Symbol=Small Cross" in r]
noercprops_saved = [len(_nqr) == 2, len(_nqs) == 1, len(_nqs) == 1 and b"SuppressAll" not in _nqs[0]]
noercprops_ok = noercprops_saved == [True] * 3 and unq.get("ok") is True and unq.get("steps_done") == unq.get("steps_total")
sheets_ok = sheets_ok and noercprops_ok
note_sheets("install_test.sh Q-100 noercprops_ok")
print("Q-100 noercprops", noercprops_saved, file=sys.stderr)
# QUEUE Q-402 step 2: noercval – both pins of R1 patched to Input pins (each patch hit once); a Generic No ERC marker on
# the SIG wire and one on the connection point of pin 1 silence the pin checks of Project › Validate (5 → 2 → 0
# violations in the script's steps); the saved Child.SchDoc holds three records 22 (two new, SuppressAll=T) and the
# Messages of the last Validate (project read back from disk) hold the header alone, none of the three pin-check kinds
unv = json.load(open(os.path.join(sys.argv[6], "ui_script_noercval.json")))
_nvr = _re.findall(rb"\|RECORD=22\|[^\x00]*", open(os.path.join(sys.argv[6], "sample_noercval", "Child.SchDoc"), "rb").read())
_nvk = (unv.get("extra") or {}).get("message_kinds") or {}
_nvp = os.path.join(sys.argv[6], "patch_noercval.txt")
noercval_saved = [os.path.isfile(_nvp) and open(_nvp).read().strip() == "1 1", len(_nvr) == 3,
                  sum(b"|SuppressAll=T" in r for r in _nvr) == 2, (unv.get("extra") or {}).get("messages") == 1,
                  not any(x in kk for kk in _nvk for x in ("floating input pins", "no driving source", "Unconnected objects in net"))]
noercval_ok = noercval_saved == [True] * 5 and unv.get("ok") is True and unv.get("steps_done") == unv.get("steps_total")
sheets_ok = sheets_ok and noercval_ok
note_sheets("install_test.sh Q-402 noercval_ok")
print("Q-402 noercval", noercval_saved, f'{unv.get("steps_done")}/{unv.get("steps_total")}', file=sys.stderr)
# QUEUE Q-400 step 1: offsheet – an Off Sheet Connector and a net label of one name stay two nets (both patches of
# Child.SchDoc hit once; the findings are steps of the script); the saved connector is renamed and still a connector;
# step 2: picked on its own symbol, Style changed from Right to Left (stored without the key)
uos = json.load(open(os.path.join(sys.argv[6], "ui_script_offsheet.json")))
_osr = _re.findall(rb"\|RECORD=17\|[^\x00]*", open(os.path.join(sys.argv[6], "sample_offsheet", "Child.SchDoc"), "rb").read())
_osp = os.path.join(sys.argv[6], "patch_offsheet.txt")
offsheet_saved = [os.path.isfile(_osp) and open(_osp).read().strip() == "1 1", len(_osr) == 1,
                  all(b"|Text=OS1" in r and b"|IsCrossSheetConnector=T" in r and b"|Style=" not in r for r in _osr)]
offsheet_ok = offsheet_saved == [True] * 3 and uos.get("ok") is True and uos.get("steps_done") == uos.get("steps_total")
sheets_ok = sheets_ok and offsheet_ok
note_sheets("install_test.sh Q-400 offsheet_ok")
print("Q-400 offsheet", offsheet_saved, f'{uos.get("steps_done")}/{uos.get("steps_total")}', file=sys.stderr)
# QUEUE Q-400 step 3: offplace – Place › Off Sheet Connector: the saved sheet has LINK7 and LINK8, both Right and turned up
uop = json.load(open(os.path.join(sys.argv[6], "ui_script_offplace.json")))
_opr = _re.findall(rb"\|RECORD=17\|[^\x00]*", open(os.path.join(sys.argv[6], "sample_offplace", "Child.SchDoc"), "rb").read())
_opk = (b"|Style=1|", b"|Orientation=1|", b"|IsCrossSheetConnector=T|")
offplace_saved = [sum(t in r and all(x in r for x in _opk) for r in _opr) for t in (b"|Text=LINK7|", b"|Text=LINK8|")]
offplace_ok = offplace_saved == [1, 1] and uop.get("ok") is True and uop.get("steps_done") == uop.get("steps_total")
sheets_ok = sheets_ok and offplace_ok
note_sheets("install_test.sh Q-400 offplace_ok")
print("Q-400 offplace", offplace_saved, f'{uop.get("steps_done")}/{uop.get("steps_total")}', file=sys.stderr)
# QUEUE Q-418: repeatsheet – a sheet symbol Repeat(CH,1,3) places its sheet three times (every check is a step of the
# script; nothing is saved)
urs = json.load(open(os.path.join(sys.argv[6], "ui_script_repeatsheet.json")))
repeatsheet_ok = urs.get("ok") is True and urs.get("steps_done") == urs.get("steps_total")
sheets_ok = sheets_ok and repeatsheet_ok
note_sheets("install_test.sh Q-418 repeatsheet_ok")
print("Q-418 repeatsheet", f'{urs.get("steps_done")}/{urs.get("steps_total")}', file=sys.stderr)
# QUEUE Q-408: findtext – Edit › Find Text… (every check is a step of the script; nothing is saved)
uft = json.load(open(os.path.join(sys.argv[6], "ui_script_findtext.json")))
findtext_ok = uft.get("ok") is True and uft.get("steps_done") == uft.get("steps_total")
sheets_ok = sheets_ok and findtext_ok
note_sheets("install_test.sh Q-408 findtext_ok")
print("Q-408 findtext", f'{uft.get("steps_done")}/{uft.get("steps_total")}', file=sys.stderr)
# QUEUE Q-383: systexts – special strings no file stores: found by their value, saved as typed
ust383 = json.load(open(os.path.join(sys.argv[6], "ui_script_systexts.json")))
systexts_saved = b"|Text==ProjectName+' '+VariantName+' '+CurrentDate|" in open(os.path.join(sys.argv[6], "sample_systexts", "Top.SchDoc"), "rb").read()
systexts_ok = systexts_saved and ust383.get("ok") is True and ust383.get("steps_done") == ust383.get("steps_total")
sheets_ok = sheets_ok and systexts_ok
note_sheets("install_test.sh Q-383 systexts_ok")
print("Q-383 systexts", systexts_saved, f'{ust383.get("steps_done")}/{ust383.get("steps_total")}', file=sys.stderr)
# QUEUE Q-409: replacetext – Edit › Replace Text…: the saved sheets have the port and the net label SYNC (was SIG) and the
# designator R7 (was R1)
urt = json.load(open(os.path.join(sys.argv[6], "ui_script_replacetext.json")))
_rt = {f: open(os.path.join(sys.argv[6], "sample_replacetext", f), "rb").read().split(b"|RECORD=") for f in ("Child.SchDoc", "Top.SchDoc")}
replacetext_saved = [sum(r.startswith(n + b"|") and t in r for r in _rt[f]) for f, n, t in (("Child.SchDoc", b"18", b"|Name=SYNC|"), ("Top.SchDoc", b"25", b"|Text=SYNC|"), ("Child.SchDoc", b"34", b"|Text=R7|"))]
replacetext_ok = replacetext_saved == [1, 1, 1] and urt.get("ok") is True and urt.get("steps_done") == urt.get("steps_total")
sheets_ok = sheets_ok and replacetext_ok
note_sheets("install_test.sh Q-409 replacetext_ok")
print("Q-409 replacetext", replacetext_saved, f'{urt.get("steps_done")}/{urt.get("steps_total")}', file=sys.stderr)
# QUEUE Q-406 / Q-407: alignsheet – Edit › Align and Move Selection by X, Y…: the saved Child.SchDoc has R1 at 3300, 2900
# mil and the note at 6300, 2900 mil (file units of 10 mil)
ual = json.load(open(os.path.join(sys.argv[6], "ui_script_alignsheet.json")))
_al = open(os.path.join(sys.argv[6], "sample_alignsheet", "Child.SchDoc"), "rb").read()
alignsheet_saved = [any(r.startswith(n + b"|") and b"|Location.X=" + x + b"|Location.Y=290|" in r for r in _al.split(b"|RECORD=")) for n, x in ((b"1", b"330"), (b"28", b"630"))]
alignsheet_ok = alignsheet_saved == [True] * 2 and ual.get("ok") is True and ual.get("steps_done") == ual.get("steps_total")
sheets_ok = sheets_ok and alignsheet_ok
note_sheets("install_test.sh Q-406 alignsheet_ok")
print("Q-406 alignsheet", alignsheet_saved, f'{ual.get("steps_done")}/{ual.get("steps_total")}', file=sys.stderr)
# QUEUE Q-012: Add New to Project wrote sample_adddoc/Sheet1.SchDoc (with the placed wire) and PCB1.PcbDoc, both listed in
# Demo.PrjPcb; Sheet2.SchDoc (Don't Save) is neither on disk nor in the project; Add Existing put
# ..\sample_adddoc_ext\Top.SchDoc into the project exactly once
uad = json.load(open(os.path.join(sys.argv[6], "ui_script_adddoc.json")))
_add = os.path.join(sys.argv[6], "sample_adddoc")
_adp = open(os.path.join(_add, "Demo.PrjPcb"), "rb").read()
_ads = os.path.join(_add, "Sheet1.SchDoc")
adddoc_saved = [os.path.isfile(_ads) and b"|RECORD=27|" in open(_ads, "rb").read(),
                os.path.isfile(os.path.join(_add, "PCB1.PcbDoc")),
                b"DocumentPath=Sheet1.SchDoc\r\n" in _adp and b"DocumentPath=PCB1.PcbDoc\r\n" in _adp,
                not os.path.exists(os.path.join(_add, "Sheet2.SchDoc")) and b"Sheet2" not in _adp,
                _adp.count(b"DocumentPath=..\\sample_adddoc_ext\\Top.SchDoc\r\n") == 1]
adddoc_ok = adddoc_saved == [True] * 5 and uad.get("ok") is True and uad.get("steps_done") == uad.get("steps_total")
sheets_ok = sheets_ok and adddoc_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and adddoc_ok")
print("Q-012 adddoc", adddoc_saved, file=sys.stderr)
# QUEUE Q-029: the board from Add New (no via / text record to copy) saved with a via and a string – Vias6 holds one
# 321-byte multi-layer via record (kind 3, layer 74), Texts6 one 252-byte record with the string "String"
ubv = json.load(open(os.path.join(sys.argv[6], "ui_script_blankvia.json")))
_bvf = os.path.join(sys.argv[6], "sample_blankvia", "PCB1.PcbDoc")
_bvb = open(_bvf, "rb").read() if os.path.isfile(_bvf) else b""
blankvia_saved = [b"\x03\x41\x01\x00\x00\x4a" in _bvb, b"\x05\xfc\x00\x00\x00" in _bvb, b"\x06String" in _bvb]
blankvia_ok = blankvia_saved == [True] * 3 and ubv.get("ok") is True and ubv.get("steps_done") == ubv.get("steps_total")
sheets_ok = sheets_ok and blankvia_ok
note_sheets("install_test.sh Q-029 blankvia_ok")
print("Q-029 blankvia", blankvia_saved, file=sys.stderr)
# QUEUE Q-031: Save Copy As › Browse… › Choose Folder (Up from the project folder) wrote BrowseCopy.SchDoc into the
# output folder (next to sample_saveasbrowse), a schematic file; the project folder has no copy
usb = json.load(open(os.path.join(sys.argv[6], "ui_script_saveasbrowse.json")))
_sbf = os.path.join(sys.argv[6], "BrowseCopy.SchDoc")
saveasbrowse_saved = [os.path.isfile(_sbf) and b"Schematic Capture Binary File" in open(_sbf, "rb").read(),
                      not os.path.exists(os.path.join(sys.argv[6], "sample_saveasbrowse", "BrowseCopy.SchDoc"))]
saveasbrowse_ok = saveasbrowse_saved == [True] * 2 and usb.get("ok") is True and usb.get("steps_done") == usb.get("steps_total")
sheets_ok = sheets_ok and saveasbrowse_ok
note_sheets("install_test.sh Q-031 saveasbrowse_ok")
print("Q-031 saveasbrowse", saveasbrowse_saved, file=sys.stderr)
# QUEUE Q-013: Save Copy As wrote sample_saveas/Backup.SchDoc and Save As Child2.SchDoc (both with the dragged note, so
# unlike the fresh Child.SchDoc); Child.SchDoc itself is unchanged; Demo.PrjPcb lists Child2.SchDoc instead of
# Child.SchDoc and not the backup
usa = json.load(open(os.path.join(sys.argv[6], "ui_script_saveas.json")))
_sad = os.path.join(sys.argv[6], "sample_saveas")
_saf = open(os.path.join(sys.argv[6], "sample_fresh", "Child.SchDoc"), "rb").read()
_sap = open(os.path.join(_sad, "Demo.PrjPcb"), "rb").read()
_sab = lambda f: open(os.path.join(_sad, f), "rb").read() if os.path.isfile(os.path.join(_sad, f)) else b""
saveas_saved = [_sab("Backup.SchDoc") not in (b"", _saf), _sab("Child2.SchDoc") not in (b"", _saf),
                _sab("Child.SchDoc") == _saf,
                b"DocumentPath=Child2.SchDoc\r\n" in _sap and b"DocumentPath=Child.SchDoc" not in _sap and b"Backup" not in _sap]
saveas_ok = saveas_saved == [True] * 4 and usa.get("ok") is True and usa.get("steps_done") == usa.get("steps_total")
sheets_ok = sheets_ok and saveas_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and saveas_ok")
print("Q-013 saveas", saveas_saved, file=sys.stderr)
# QUEUE Q-014: the first drag of Child.SchDoc was closed with Don't Save (dropped), the second saved by Close Project's
# question – the note moved 500 mil exactly ONCE (Location.X 150 -> 650, Corner.X 350 -> 850)
ucc14 = json.load(open(os.path.join(sys.argv[6], "ui_script_closecmd.json")))
_cc14 = open(os.path.join(sys.argv[6], "sample_closecmd", "Child.SchDoc"), "rb").read()
_cc14_rec = next((r for r in _cc14.split(b"|RECORD=28|")[1:2]), b"").split(b"\x00")[0]
closecmd_saved = [b"Location.X=650" in _cc14_rec, b"Corner.X=850" in _cc14_rec]
closecmd_ok = closecmd_saved == [True] * 2 and ucc14.get("ok") is True and ucc14.get("steps_done") == ucc14.get("steps_total")
sheets_ok = sheets_ok and closecmd_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and closecmd_ok")
print("Q-014 closecmd", closecmd_saved, file=sys.stderr)
# QUEUE Q-015: Place › Part with the two-part DUAL (Dual.SchLib) – U1 part 1 at 150, U1 part 2 at 250, U2 at 350 turned
# into part 2 by Properties › Part (file units of 10 mil); the designators are stored without the part letter
upm15 = json.load(open(os.path.join(sys.argv[6], "ui_script_partmulti.json")))
_pm15 = open(os.path.join(sys.argv[6], "sample_partmulti", "Child.SchDoc"), "rb").read()
_pm15_recs = [r.split(b"\x00")[0] + b"|" for r in _pm15.split(b"|RECORD=")[1:]]
def _pm15_get(r, k):
    m = _re.search(rb"\|" + k + rb"=([^|]*)\|", r, _re.I)
    return m.group(1) if m else None
_pm15_comp = sorted((int(_pm15_get(r, rb"Location\.X") or 0), int(_pm15_get(r, b"CurrentPartId") or 1)) for r in _pm15_recs if r.startswith(b"1|") and _pm15_get(r, b"LibReference") == b"DUAL")
_pm15_des = sorted(_pm15_get(r, b"Text").decode() for r in _pm15_recs if r.startswith(b"34|") and (_pm15_get(r, b"Text") or b"")[:1] == b"U")
# Q-329: DUAL has no comment in the library ("*") - each placed part shows its name, 10 (100 mil) under its body
_pm15_cmt = sorted((int(_pm15_get(r, rb"Location\.X") or 0), _pm15_get(r, rb"Location\.Y"), _pm15_get(r, b"Text")) for r in _pm15_recs if r.startswith(b"41|") and _pm15_get(r, b"Name") == b"Comment" and _pm15_get(r, b"Text") in (b"DUAL", b"*") and not _pm15_get(r, b"IsHidden"))
partmulti_saved = [_pm15_comp == [(150, 1), (250, 2), (350, 2)], _pm15_des == ["U1", "U1", "U2"], _pm15_cmt == [(x, b"134", b"DUAL") for x in (140, 240, 340)]]
partmulti_ok = partmulti_saved == [True] * 3 and upm15.get("ok") is True and upm15.get("steps_done") == upm15.get("steps_total")
sheets_ok = sheets_ok and partmulti_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and partmulti_ok")
print("Q-015 partmulti", partmulti_saved, _pm15_comp, _pm15_des, _pm15_cmt, file=sys.stderr)
# QUEUE Q-032: Alpha Numeric Suffix is a user preference – preferences.json of the step's config folder holds Colon, the
# saved sheet keeps the two DUAL parts as CurrentPartId 1 / 2 and designators without any suffix; both runs drew the form
ups32 = [json.load(open(os.path.join(sys.argv[6], f))) for f in ("ui_script_partsuffix.json", "ui_script_partsuffix2.json")]
_ps32_pref = json.load(open(os.path.join(sys.argv[6], "partsuffix_cfg", "preferences.json"))).get("part_suffix")
_ps32 = open(os.path.join(sys.argv[6], "sample_partsuffix", "Child.SchDoc"), "rb").read()
_ps32_recs = [r.split(b"\x00")[0] + b"|" for r in _ps32.split(b"|RECORD=")[1:]]
_ps32_comp = sorted((int(_pm15_get(r, rb"Location\.X") or 0), int(_pm15_get(r, b"CurrentPartId") or 1)) for r in _ps32_recs if r.startswith(b"1|") and _pm15_get(r, b"LibReference") == b"DUAL")
_ps32_des = [(_pm15_get(r, b"Text") or b"").decode("latin-1") for r in _ps32_recs if r.startswith(b"34|") and (_pm15_get(r, b"Text") or b"")[:1] == b"U"]
partsuffix_saved = [_ps32_pref == "Colon", _ps32_comp == [(150, 1), (250, 2)], _ps32_des == ["U1", "U1"]]
partsuffix_ok = partsuffix_saved == [True] * 3 and all(u.get("ok") is True and u.get("steps_done") == u.get("steps_total") for u in ups32)
sheets_ok = sheets_ok and partsuffix_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and partsuffix_ok")
print("Q-032 partsuffix", partsuffix_saved, _ps32_pref, _ps32_comp, _ps32_des, file=sys.stderr)
# QUEUE Q-016: Document Options › electrical grid on with Snap Distance 50 mil, Snap Grid 10 mil (sheet record, file units
# of 10 mil); the wire started 30 mil off the SIG port snapped onto it (5000,2000 mil) – the snap grid alone gives 503,203
ueg16 = json.load(open(os.path.join(sys.argv[6], "ui_script_elecgrid.json")))
_eg16 = open(os.path.join(sys.argv[6], "sample_elecgrid", "Child.SchDoc"), "rb").read()
_eg16_recs = [r.split(b"\x00")[0] + b"|" for r in _eg16.split(b"|RECORD=")[1:]]
_eg16_sheet = next((r for r in _eg16_recs if r.startswith(b"31|")), b"")
_eg16_wires = [(_pm15_get(r, b"X1"), _pm15_get(r, b"Y1"), _pm15_get(r, b"X2"), _pm15_get(r, b"Y2")) for r in _eg16_recs if r.startswith(b"27|") and _pm15_get(r, b"LocationCount") == b"2"]
elecgrid_saved = [_pm15_get(_eg16_sheet, b"HotSpotGridOn") == b"T", _pm15_get(_eg16_sheet, b"HotSpotGridSize") == b"5", _pm15_get(_eg16_sheet, b"SnapGridSize") == b"1", (b"500", b"200", b"560", b"200") in _eg16_wires]
elecgrid_ok = elecgrid_saved == [True] * 4 and ueg16.get("ok") is True and ueg16.get("steps_done") == ueg16.get("steps_total")
sheets_ok = sheets_ok and elecgrid_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and elecgrid_ok")
print("Q-016 elecgrid", elecgrid_saved, _eg16_wires, file=sys.stderr)
# QUEUE Q-338: netnegate / netnegate2 – the placed and the edited net name keep their backslashes in the saved sheet, the
# reopened sheet shows both bars
_nn338 = open(os.path.join(sys.argv[6], "sample_netnegate", "Child.SchDoc"), "rb").read()
netnegate_saved = [_nn338.count(b"|Text=" + x + b"|") + _nn338.count(b"|Text=" + x + b"\x00") for x in (b"N\\R\\S\\T\\", b"D\\9", b"D\\8")]
netnegate_ok = netnegate_saved == [1, 1, 0]
for _nn338_f in ("ui_script_netnegate.json", "ui_script_netnegate2.json"):
    _nn338_u = json.load(open(os.path.join(sys.argv[6], _nn338_f)))
    netnegate_ok = netnegate_ok and _nn338_u.get("ok") is True and _nn338_u.get("steps_done") == _nn338_u.get("steps_total")
sheets_ok = sheets_ok and netnegate_ok
note_sheets("install_test.sh Q-338 netnegate_ok")
print("Q-338 netnegate", netnegate_saved, file=sys.stderr)
# QUEUE Q-348: G / Shift+G / Snap On-Off / View › Grids › Toggle Snap Grid on Child.SchDoc, saved snap grid 10 mil (file
# units of 10 mil) with snap on
usn348 = json.load(open(os.path.join(sys.argv[6], "ui_script_sheetsnap.json")))
_sn348 = open(os.path.join(sys.argv[6], "sample_sheetsnap", "Child.SchDoc"), "rb").read()
_sn348_recs = [r.split(b"\x00")[0] + b"|" for r in _sn348.split(b"|RECORD=")[1:]]
_sn348_sheet = next((r for r in _sn348_recs if r.startswith(b"31|")), b"")
sheetsnap_saved = [_pm15_get(_sn348_sheet, b"SnapGridSize") == b"2", _pm15_get(_sn348_sheet, b"SnapGridSize_Frac") == b"50000", _pm15_get(_sn348_sheet, b"SnapGridOn") == b"T"]
sheetsnap_ok = sheetsnap_saved == [True] * 3 and usn348.get("ok") is True and usn348.get("steps_done") == usn348.get("steps_total")
sheets_ok = sheets_ok and sheetsnap_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and sheetsnap_ok")
print("Q-348 sheetsnap", sheetsnap_saved, file=sys.stderr)
# QUEUE Q-347 / Q-306: docoptions – Properties › Page Options of Child.SchDoc, saved: a custom page with a title block
udo347 = json.load(open(os.path.join(sys.argv[6], "ui_script_docoptions.json")))
_do347 = open(os.path.join(sys.argv[6], "sample_docoptions", "Child.SchDoc"), "rb").read()
_do347_recs = [r.split(b"\x00")[0] + b"|" for r in _do347.split(b"|RECORD=")[1:]]
_do347_sheet = next((r for r in _do347_recs if r.startswith(b"31|")), b"")
docoptions_saved = [(b"|" + kv + b"|") in _do347_sheet for kv in (b"UseCustomSheet=T", b"CustomX=1300", b"CustomY=1570", b"CustomXZones=5", b"CustomYZones=4", b"CustomMarginWidth=30", b"TitleBlockOn=T", b"BorderOn=T")] + [key not in _do347_sheet for key in (b"|SheetStyle=", b"|ReferenceZonesOn=")]
docoptions_ok = docoptions_saved == [True] * 10 and udo347.get("ok") is True and udo347.get("steps_done") == udo347.get("steps_total")
sheets_ok = sheets_ok and docoptions_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and docoptions_ok")
print("Q-347 docoptions", docoptions_saved, file=sys.stderr)
# QUEUE Q-371: selcopper – Edit › Select › Connected Copper / Ctrl+H on Demo.PcbDoc: the copper piece under each click is
# the selection, Esc ends the command (every check is a step of the script)
usc371 = json.load(open(os.path.join(sys.argv[6], "ui_script_selcopper.json")))
selcopper_ok = usc371.get("ok") is True and usc371.get("steps_done") == usc371.get("steps_total")
sheets_ok = sheets_ok and selcopper_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and selcopper_ok")
print("Q-371 selcopper", selcopper_ok, usc371.get("steps_done"), "/", usc371.get("steps_total"), file=sys.stderr)
# QUEUE Q-372: selphys – Edit › Select › Physical Connection (+ Single Layer) on Demo.PcbDoc: track + via between the
# pads, the track alone on its layer, right-click entry (every check is a step of the script)
usc372 = json.load(open(os.path.join(sys.argv[6], "ui_script_selphys.json")))
selphys_ok = usc372.get("ok") is True and usc372.get("steps_done") == usc372.get("steps_total")
sheets_ok = sheets_ok and selphys_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and selphys_ok")
print("Q-372 selphys", selphys_ok, usc372.get("steps_done"), "/", usc372.get("steps_total"), file=sys.stderr)
# QUEUE Q-373, Q-385: boardselect – Edit › Select and Edit › Deselect on Demo.PcbDoc, the script waits for the number
# of selected objects after every command
ubs373 = json.load(open(os.path.join(sys.argv[6], "ui_script_boardselect.json")))
boardselect_ok = ubs373.get("ok") is True and ubs373.get("steps_done") == ubs373.get("steps_total")
sheets_ok = sheets_ok and boardselect_ok
note_sheets("install_test.sh Q-373 boardselect_ok")
print("Q-373 boardselect", boardselect_ok, ubs373.get("steps_done"), "/", ubs373.get("steps_total"), file=sys.stderr)
# QUEUE Q-397: picklist – a click on two board objects on top of each other opens the pick list; Esc, a chosen row, one
# object without a list, the preference off (every check is a step of the script)
upl397 = json.load(open(os.path.join(sys.argv[6], "ui_script_picklist.json")))
picklist_ok = upl397.get("ok") is True and upl397.get("steps_done") == upl397.get("steps_total")
sheets_ok = sheets_ok and picklist_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and picklist_ok")
print("Q-397 picklist", picklist_ok, upl397.get("steps_done"), "/", upl397.get("steps_total"), file=sys.stderr)
# QUEUE Q-495: cursorinfo – Shift+H and the net under the pointer on Demo.PcbDoc (every check is a step of the script)
uci495 = json.load(open(os.path.join(sys.argv[6], "ui_script_cursorinfo.json")))
cursorinfo_ok = uci495.get("ok") is True and uci495.get("steps_done") == uci495.get("steps_total")
sheets_ok = sheets_ok and cursorinfo_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and cursorinfo_ok")
print("Q-495 cursorinfo", cursorinfo_ok, uci495.get("steps_done"), "/", uci495.get("steps_total"), file=sys.stderr)
# QUEUE Q-398: arrangerect – Tools › Component Placement › Arrange Within Rectangle: the saved Demo.PcbDoc has R1 and MH1
# at their places in the clicked rectangle (800 ... 1300 x 700 ... 1000 mil), side by side on the 0.1 mm snap grid
uar398 = json.load(open(os.path.join(sys.argv[6], "ui_script_arrangerect.json")))
_ar398 = open(os.path.join(sys.argv[6], "sample_arrangerect", "Demo.PcbDoc"), "rb").read()
arrangerect_saved = [x in _ar398 for x in (b"|X=850.3937mil|Y=980.315mil|PATTERN=R0603|", b"|X=921.2598mil|Y=988.189mil|PATTERN=MH|")]
arrangerect_ok = arrangerect_saved == [True] * 2 and uar398.get("ok") is True and uar398.get("steps_done") == uar398.get("steps_total")
sheets_ok = sheets_ok and arrangerect_ok
note_sheets("install_test.sh Q-398 arrangerect_ok")
print("Q-398 arrangerect", arrangerect_saved, uar398.get("steps_done"), "/", uar398.get("steps_total"), file=sys.stderr)
# QUEUE Q-482: reposition – the saved Demo.PcbDoc has R1, turned by 90°, and MH1 at the clicked places (900, 700) and
# (1200, 700) mil on the 0.1 mm snap grid
urp482 = json.load(open(os.path.join(sys.argv[6], "ui_script_reposition.json")))
_rp482 = open(os.path.join(sys.argv[6], "sample_reposition", "Demo.PcbDoc"), "rb").read()
reposition_saved = [x in _rp482 for x in (b"|X=901.5748mil|Y=700.7874mil|PATTERN=R0603|ROTATION= 9.00000000000000E+0001|", b"|X=1200.7874mil|Y=700.7874mil|PATTERN=MH|ROTATION= 0.0|")]
reposition_ok = reposition_saved == [True] * 2 and urp482.get("ok") is True and urp482.get("steps_done") == urp482.get("steps_total")
sheets_ok = sheets_ok and reposition_ok
note_sheets("install_test.sh Q-482 reposition_ok")
print("Q-482 reposition", reposition_saved, urp482.get("steps_done"), "/", urp482.get("steps_total"), file=sys.stderr)
# QUEUE Q-504: placeimage – Place › Image…: the saved Demo.PcbDoc has two regions on Bottom Overlay, in both region streams,
# one of them with one hole (the u16 eight bytes before the text of the record)
upi504 = json.load(open(os.path.join(sys.argv[6], "ui_script_placeimage.json")))
_pi504 = open(os.path.join(sys.argv[6], "sample_placeimage", "Demo.PcbDoc"), "rb").read()
placeimage_holes = sorted(x[-8] for x in _pi504.split(b"V7_LAYER=BOTTOMOVERLAY|")[:-1])
placeimage_ok = placeimage_holes == [0, 0, 1, 1] and upi504.get("ok") is True and upi504.get("steps_done") == upi504.get("steps_total")
sheets_ok = sheets_ok and placeimage_ok
note_sheets("install_test.sh Q-504 placeimage_ok")
print("Q-504 placeimage", placeimage_holes, upi504.get("steps_done"), "/", upi504.get("steps_total"), file=sys.stderr)
# fpmodel – PCB Library › 3D Model…: the body record of R0603 in the saved Sample.PcbLib names the embedded model, turned by
# 90 degrees about Z and 0.1 mm above the board
ufpm = json.load(open(os.path.join(sys.argv[6], "ui_script_fpmodel.json")))
_fpm = open(os.path.join(sys.argv[6], "sample_fpmodel", "Sample.PcbLib"), "rb").read()
fpmodel_saved = b"|MODEL.EMBED=TRUE|MODEL.NAME=box.step|" in _fpm and b"|MODEL.3D.ROTZ=90.000|MODEL.3D.DZ=3.937mil|" in _fpm
fpmodel_ok = fpmodel_saved and ufpm.get("ok") is True and ufpm.get("steps_done") == ufpm.get("steps_total")
sheets_ok = sheets_ok and fpmodel_ok
note_sheets("install_test.sh fpmodel_ok")
print("fpmodel", fpmodel_saved, ufpm.get("steps_done"), "/", ufpm.get("steps_total"), file=sys.stderr)
# fpupdate – Tools › Update Footprints From Libraries…: the saved Demo.PcbDoc has the 3D model of R1 from Sample.PcbLib
ufpu = json.load(open(os.path.join(sys.argv[6], "ui_script_fpupdate.json")))
fpupdate_saved = b"|MODEL.NAME=box.step|" in open(os.path.join(sys.argv[6], "sample_fpupdate", "Demo.PcbDoc"), "rb").read()
fpupdate_ok = fpupdate_saved and ufpu.get("ok") is True and ufpu.get("steps_done") == ufpu.get("steps_total")
sheets_ok = sheets_ok and fpupdate_ok
note_sheets("install_test.sh fpupdate_ok")
print("fpupdate", fpupdate_saved, ufpu.get("steps_done"), "/", ufpu.get("steps_total"), file=sys.stderr)
# padprops – Properties of a pad: the saved Sample.PcbLib has the rectangular surface pad 0.6 x 1.2 mm without a hole and
# the through-hole pad 1.6 x 1.2 mm with a slot of 0.7 x 1.1 mm at 90 degrees (sizes of the three layers, hole, shapes in the pad
# record; kind, length and angle of the slot)
upad = json.load(open(os.path.join(sys.argv[6], "ui_script_padprops.json")))
_pad_lib = open(os.path.join(sys.argv[6], "sample_padprops", "Sample.PcbLib"), "rb").read()
def _pad_bytes(x, y, hole, shape):
    return b"".join(v.to_bytes(4, "little") for v in (x, y, x, y, x, y, hole)) + bytes([shape] * 3)
_pad_slot = bytes([2]) + (433071).to_bytes(4, "little") + bytes([0, 0, 0, 0, 0, 0x80, 0x56, 0x40])
padprops_saved = [_pad_bytes(236220, 472441, 0, 2) in _pad_lib, _pad_bytes(629921, 472441, 275591, 1) in _pad_lib, _pad_slot in _pad_lib]
padprops_ok = padprops_saved == [True] * 3 and upad.get("ok") is True and upad.get("steps_done") == upad.get("steps_total")
sheets_ok = sheets_ok and padprops_ok
note_sheets("install_test.sh padprops_ok")
print("padprops", padprops_saved, upad.get("steps_done"), "/", upad.get("steps_total"), file=sys.stderr)
# QUEUE Q-456: pouredge – the GND pour dragged over the right board edge (40 mm): its copper beyond 40.5 mm is in the
# Gerber file of the bottom layer, and the script has seen the warning at the output and in Order PCB
uo456 = json.load(open(os.path.join(sys.argv[6], "ui_script_pouredge.json")))
_o456 = open(os.path.join(sys.argv[6], "sample_pouredge", "Project Outputs for Demo", "Gerber", "copper_l2.gbr")).read()
pouredge_copper = max((int(x) for x in _re.findall(r"(?m)^X(\d+)Y", _o456)), default=0) > 40500000
pouredge_ok = pouredge_copper and uo456.get("ok") is True and uo456.get("steps_done") == uo456.get("steps_total")
sheets_ok = sheets_ok and pouredge_ok
note_sheets("install_test.sh Q-456 pouredge_ok")
print("Q-456 pouredge", pouredge_copper, uo456.get("steps_done"), "/", uo456.get("steps_total"), file=sys.stderr)
# QUEUE Q-395: boardorigin – Edit › Origin › Set: the board record of the saved Demo.PcbDoc has the clicked origin
uo395 = json.load(open(os.path.join(sys.argv[6], "ui_script_boardorigin.json")))
_o395 = open(os.path.join(sys.argv[6], "sample_boardorigin", "Demo.PcbDoc"), "rb").read()
boardorigin_saved = b"|ORIGINX=1000mil|ORIGINY=500mil|" in _o395
boardorigin_ok = boardorigin_saved and uo395.get("ok") is True and uo395.get("steps_done") == uo395.get("steps_total")
sheets_ok = sheets_ok and boardorigin_ok
note_sheets("install_test.sh Q-395 boardorigin_ok")
print("Q-395 boardorigin", boardorigin_saved, uo395.get("steps_done"), "/", uo395.get("steps_total"), file=sys.stderr)
# QUEUE Q-440: pourshelve – the GND pour shelved and saved: its record keeps the layer and the name of its net
uo440 = json.load(open(os.path.join(sys.argv[6], "ui_script_pourshelve.json")))
_o440 = open(os.path.join(sys.argv[6], "sample_pourshelve", "Demo.PcbDoc"), "rb").read()
pourshelve_saved = bool(_re.search(rb"\|SHELVED=TRUE\|[^\x00]*RESTORELAYER=BOTTOM[^\x00]*\|RESTORENET=GND[|\x00]", _o440))
pourshelve_ok = pourshelve_saved and uo440.get("ok") is True and uo440.get("steps_done") == uo440.get("steps_total")
sheets_ok = sheets_ok and pourshelve_ok
note_sheets("install_test.sh Q-440 pourshelve_ok")
print("Q-440 pourshelve", pourshelve_saved, uo440.get("steps_done"), "/", uo440.get("steps_total"), file=sys.stderr)
# QUEUE Q-344: altdrag – Alt held during a board drag keeps one axis: the saved Demo.PcbDoc has R1 still at Y 600 mil and
# the free pad 1 (70 mil) still at X 300 mil, both moved along the other axis on the 0.1 mm snap grid
uad344 = json.load(open(os.path.join(sys.argv[6], "ui_script_altdrag.json")))
_ad344 = open(os.path.join(sys.argv[6], "sample_altdrag", "Demo.PcbDoc"), "rb").read()
altdrag_saved = [x in _ad344 for x in (b"|X=450.3937mil|Y=600mil|PATTERN=R0603|", _st.pack("<3i", 3000000, 9905512, 700000))]
altdrag_ok = altdrag_saved == [True] * 2 and uad344.get("ok") is True and uad344.get("steps_done") == uad344.get("steps_total")
sheets_ok = sheets_ok and altdrag_ok
note_sheets("install_test.sh Q-344 altdrag_ok")
print("Q-344 altdrag", altdrag_saved, uad344.get("steps_done"), "/", uad344.get("steps_total"), file=sys.stderr)
# QUEUE Q-293: ctrldrag – a part dragged with Ctrl held moves alone: the saved Child.SchDoc has R1 at its new place and
# both of its wires where they were
ucd293 = json.load(open(os.path.join(sys.argv[6], "ui_script_ctrldrag.json")))
_cd293 = open(os.path.join(sys.argv[6], "sample_ctrldrag", "Child.SchDoc"), "rb").read()
ctrldrag_saved = [x in _cd293 for x in (b"|RECORD=1|Location.X=350|Location.Y=320|", b"|X1=300|Y1=340|X2=300|Y2=400|", b"|X1=300|Y1=260|X2=300|Y2=200|X3=500|Y3=200|")]
ctrldrag_ok = ctrldrag_saved == [True] * 3 and ucd293.get("ok") is True and ucd293.get("steps_done") == ucd293.get("steps_total")
sheets_ok = sheets_ok and ctrldrag_ok
note_sheets("install_test.sh Q-293 ctrldrag_ok")
print("Q-293 ctrldrag", ctrldrag_saved, ucd293.get("steps_done"), "/", ucd293.get("steps_total"), file=sys.stderr)
# QUEUE Q-233: xprobe – Tools › Cross Probe between the sheet and the board (edits nothing, so the report is the proof)
uxp233 = json.load(open(os.path.join(sys.argv[6], "ui_script_xprobe.json")))
xprobe_ok = uxp233.get("ok") is True and uxp233.get("steps_done") == uxp233.get("steps_total")
sheets_ok = sheets_ok and xprobe_ok
note_sheets("install_test.sh Q-233 xprobe_ok")
print("Q-233 xprobe", xprobe_ok, uxp233.get("steps_done"), "/", uxp233.get("steps_total"), file=sys.stderr)
# QUEUE Q-483: netcolors – View › Set Net Colors on two sheets, F5 on the board, clearing; the sheets and the project file
# are the same bytes as those of the xprobe sample, which never had a net color
unc483 = json.load(open(os.path.join(sys.argv[6], "ui_script_netcolors.json")))
_nc483 = lambda d, n: open(os.path.join(sys.argv[6], d, n), "rb").read()
netcolors_same = [_nc483("sample_netcolors", n) == _nc483("sample_xprobe", n) for n in ("Top.SchDoc", "Child.SchDoc", "Demo.PrjPcb")]
netcolors_ok = netcolors_same == [True] * 3 and unc483.get("ok") is True and unc483.get("steps_done") == unc483.get("steps_total")
sheets_ok = sheets_ok and netcolors_ok
note_sheets("install_test.sh Q-483 netcolors_ok")
print("Q-483 netcolors", netcolors_same, unc483.get("steps_done"), "/", unc483.get("steps_total"), file=sys.stderr)
# QUEUE Q-386: sheetnet – the net highlight on the sheets and Edit › Select › Connection (edits nothing, so the
# report is the proof)
unh386 = json.load(open(os.path.join(sys.argv[6], "ui_script_sheetnet.json")))
sheetnet_ok = unh386.get("ok") is True and unh386.get("steps_done") == unh386.get("steps_total")
sheets_ok = sheets_ok and sheetnet_ok
note_sheets("install_test.sh Q-386 sheetnet_ok")
print("Q-386 sheetnet", sheetnet_ok, unh386.get("steps_done"), "/", unh386.get("steps_total"), file=sys.stderr)
# QUEUE Q-233: xselect – Tools › Cross Select Mode, sheet to board and back (edits nothing, so the report is the proof)
uxs233 = json.load(open(os.path.join(sys.argv[6], "ui_script_xselect.json")))
xselect_ok = uxs233.get("ok") is True and uxs233.get("steps_done") == uxs233.get("steps_total")
sheets_ok = sheets_ok and xselect_ok
note_sheets("install_test.sh Q-233 xselect_ok")
print("Q-233 xselect", xselect_ok, uxs233.get("steps_done"), "/", uxs233.get("steps_total"), file=sys.stderr)
# QUEUE Q-233: xwindows – the sheet in a window of its own, the board in the main window (edits nothing)
uxw233 = json.load(open(os.path.join(sys.argv[6], "ui_script_xwindows.json")))
xwindows_ok = uxw233.get("ok") is True and uxw233.get("steps_done") == uxw233.get("steps_total")
sheets_ok = sheets_ok and xwindows_ok
note_sheets("install_test.sh Q-233 xwindows_ok")
print("Q-233 xwindows", xwindows_ok, uxw233.get("steps_done"), "/", uxw233.get("steps_total"), file=sys.stderr)
# QUEUE Q-481: hierarchy – Tools › Up/Down Hierarchy and Ctrl + double-click between the sheets (the patch hit once)
uhi481 = json.load(open(os.path.join(sys.argv[6], "ui_script_hierarchy.json")))
hierarchy_ok = open(os.path.join(sys.argv[6], "patch_hierarchy.txt")).read().split() == ["1"] and uhi481.get("ok") is True and uhi481.get("steps_done") == uhi481.get("steps_total")
sheets_ok = sheets_ok and hierarchy_ok
note_sheets("install_test.sh Q-481 hierarchy_ok")
print("Q-481 hierarchy", hierarchy_ok, uhi481.get("steps_done"), "/", uhi481.get("steps_total"), file=sys.stderr)
# QUEUE Q-285: pinshort – pads of R1 and R2 without a net dragged onto each other are a short; the report page (written
# by the last check, after Redo) names both pads
uq285 = json.load(open(os.path.join(sys.argv[6], "ui_script_pinshort.json")))
_q285p = os.path.join(sys.argv[6], "sample_pinshort", "MoreViolations", "Project Outputs for MoreViolations", "Design Rule Check - MoreViolations.html")
_q285h = open(_q285p, encoding="utf-8").read() if os.path.exists(_q285p) else ""
pinshort_report = "Short-Circuit: Pad R1-2 touches Pad R2-1" in _q285h
pinshort_ok = pinshort_report and uq285.get("ok") is True and uq285.get("steps_done") == uq285.get("steps_total")
sheets_ok = sheets_ok and pinshort_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and pinshort_ok")
print("Q-285 pinshort", pinshort_ok, uq285.get("steps_done"), "/", uq285.get("steps_total"), "report", pinshort_report, file=sys.stderr)
# pdn / pdnerr – Power Analysis on Power/Power.PrjPcb: the report holds the drops worked out by hand (2 A: 5.957 mV in
# P3V3, 4.926 mV in GND), the setup lies beside the project; the sample writes the board before the project file, so a
# board file that is not newer than the project file was never written again
def _pdn(report, sample, name="Power"):
    r = json.load(open(os.path.join(sys.argv[6], report)))
    d = os.path.join(sys.argv[6], sample, name)
    steps = r.get("ok") is True and r.get("steps_done") == r.get("steps_total")
    return steps and os.path.getmtime(os.path.join(d, name + ".PcbDoc")) <= os.path.getmtime(os.path.join(d, name + ".PrjPcb")), d
pdn_ok, _pdn_d = _pdn("ui_script_pdn.json", "sample_pdn")
def _pdn_report(d, name):
    page = os.path.join(d, "Project Outputs for " + name, "Power Analysis - " + name + ".html")
    html = open(page, encoding="utf-8").read() if os.path.exists(page) else ""
    drops = [_re.search(r"<td>" + n + r"</td>.*?>([0-9.]+) mV<", html) for n in ("P3V3", "GND")]
    drops = [float(m.group(1)) if m else 0.0 for m in drops]
    return html, drops, all(abs(d - w) <= 0.01 * w for d, w in zip(drops, (5.957, 4.926)))
_pdn_html, pdn_drops, _pdn_known = _pdn_report(_pdn_d, "Power")
pdn_ok = pdn_ok and _pdn_known
pdn_ok = pdn_ok and "not yet against a measured board" in _pdn_html
_pdn_file = os.path.join(_pdn_d, "Power.TrPdn")
pdn_ok = pdn_ok and os.path.exists(_pdn_file) and '"current_ua": 2000000' in open(_pdn_file, encoding="utf-8").read()
pdnerr_ok, _pdn_e = _pdn("ui_script_pdnerr.json", "sample_pdnerr")
pdnerr_ok = pdnerr_ok and not os.path.exists(os.path.join(_pdn_e, "Power.TrPdn"))
# pdnsch – the same board with its schematic: the same drops
pdnsch_ok, _pdn_s = _pdn("ui_script_pdnsch.json", "sample_pdnsch", "PowerSheets")
_pdnsch_html, pdnsch_drops, _pdnsch_known = _pdn_report(_pdn_s, "PowerSheets")
pdnsch_ok = pdnsch_ok and _pdnsch_known and "Schematic and board differ" not in _pdnsch_html
# pdnz – the impedance of a rail: the values the board does not give are saved with the setup, the load too
pdnz_ok, _pdn_z = _pdn("ui_script_pdnz.json", "sample_pdnz", "PowerPlanes")
_pdnz_file = os.path.join(_pdn_z, "PowerPlanes.TrPdn")
_pdnz_set = json.load(open(_pdnz_file, encoding="utf-8")).get("impedance", []) if os.path.exists(_pdnz_file) else []
pdnz_ok = pdnz_ok and len(_pdnz_set) == 1 and _pdnz_set[0]["load"]["designator"] == "U1"
pdnz_ok = pdnz_ok and [c["esr_uohm"] for c in _pdnz_set[0]["capacitors"]] == [5000, 20000, 20000, 20000]
_pdnz_page = os.path.join(_pdn_z, "Project Outputs for PowerPlanes", "Impedance - PowerPlanes.html")
_pdnz_html = open(_pdnz_page, encoding="utf-8").read() if os.path.exists(_pdnz_page) else ""
pdnz_ok = pdnz_ok and "Proposed capacitors (1)" in _pdnz_html and "not yet against a measured board" in _pdnz_html
sheets_ok = sheets_ok and pdn_ok and pdnerr_ok and pdnsch_ok and pdnz_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and pdn_ok and pdnerr_ok and pdnsch_ok and pdnz_ok")
print("Power Analysis pdn", pdn_ok, "drops in mV", pdn_drops, "pdnerr", pdnerr_ok, "pdnsch", pdnsch_ok, pdnsch_drops, "pdnz", pdnz_ok, file=sys.stderr)
# QUEUE Q-033: electrical grid while dragging / pasting (file units of 10 mil, Snap Grid 10 mil): the pasted copy of R1
# sits at 300,160 (its pin 1 end on the junction; the grid alone gives 299,162), the dragged R1 at 500,240 (pin 2 end on
# the SIG port; the grid alone gives 499,242)
ued33 = json.load(open(os.path.join(sys.argv[6], "ui_script_elecdrag.json")))
_ed33 = open(os.path.join(sys.argv[6], "sample_elecdrag", "Child.SchDoc"), "rb").read()
_ed33_recs = [r.split(b"\x00")[0] + b"|" for r in _ed33.split(b"|RECORD=")[1:]]
_ed33_res = sorted((_pm15_get(r, rb"Location\.X"), _pm15_get(r, rb"Location\.Y")) for r in _ed33_recs if r.startswith(b"1|") and _pm15_get(r, b"LibReference") == b"RES")
elecdrag_saved = [_ed33_res == [(b"300", b"160"), (b"500", b"240")]]
elecdrag_ok = elecdrag_saved == [True] and ued33.get("ok") is True and ued33.get("steps_done") == ued33.get("steps_total")
sheets_ok = sheets_ok and elecdrag_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and elecdrag_ok")
print("Q-033 elecdrag", elecdrag_saved, _ed33_res, file=sys.stderr)
# QUEUE Q-073: the Annotate settings stored in the project file when the window closed
uao73 = json.load(open(os.path.join(sys.argv[6], "ui_script_annotateopts.json")))
_ao73 = open(os.path.join(sys.argv[6], "sample_annotateopts", "Demo.PrjPcb"), "rb").read().decode("latin-1")
_ao73_ann = _ao73.split("[Annotate]", 1)[1].split("\r\n[", 1)[0] if "[Annotate]" in _ao73 else ""
_ao73_doc1 = _ao73.split("[Document1]", 1)[1].split("\r\n[", 1)[0] if "[Document1]" in _ao73 else ""
annotateopts_saved = ["\r\nReplaceSubparts=1\r\n" in _ao73_ann + "\r\n", "\r\nMatchParameter1=Library Reference\r\n" in _ao73_ann + "\r\n", "MatchParameter2=" not in _ao73_ann, "\r\nAnnotationEnabled=1\r\n" in _ao73_doc1 + "\r\n", "\r\nAnnotateOrder=0" in _ao73_doc1]
annotateopts_ok = annotateopts_saved == [True] * 5 and uao73.get("ok") is True and uao73.get("steps_done") == uao73.get("steps_total")
sheets_ok = sheets_ok and annotateopts_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and annotateopts_ok")
print("Q-073 annotateopts", annotateopts_saved, file=sys.stderr)
# QUEUE Q-106: Back Annotate Schematics from the WAS-IS file – R1 renamed R7 in Child.SchDoc, the WAS file only read
uba106 = json.load(open(os.path.join(sys.argv[6], "ui_script_backannot.json")))
_ba106 = open(os.path.join(sys.argv[6], "sample_backannot", "Child.SchDoc"), "rb").read()
_ba106_was = open(os.path.join(sys.argv[6], "sample_backannot", "Demo 07.12.2026 02-30-00.WAS"), "rb").read()
backannot_saved = [b"|Text=R7|Name=Designator|" in _ba106, b"|Text=R1|Name=Designator|" not in _ba106, _ba106_was.replace(b"\r\n", b"\n") == b"r1 R7\nX9 X10\nR3\n"]
backannot_ok = backannot_saved == [True] * 3 and uba106.get("ok") is True and uba106.get("steps_done") == uba106.get("steps_total")
sheets_ok = sheets_ok and backannot_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and backannot_ok")
print("Q-106 backannot", backannot_saved, file=sys.stderr)
# QUEUE Q-073: Number Schematic Sheets – the sheets' own parameters (records without an owner) and the project option
usn73 = json.load(open(os.path.join(sys.argv[6], "ui_script_sheetnum.json")))
def _sn73(doc):
    d = open(os.path.join(sys.argv[6], "sample_sheetnum", doc), "rb").read()
    recs = [r.split(b"\x00")[0] + b"|" for r in d.split(b"|RECORD=")[1:]]
    return {_pm15_get(r, b"Name"): _pm15_get(r, b"Text") for r in recs if r.startswith(b"41|") and _pm15_get(r, b"OwnerIndex") is None}
_sn73_top, _sn73_child = _sn73("Top.SchDoc"), _sn73("Child.SchDoc")
_sn73_prj = open(os.path.join(sys.argv[6], "sample_sheetnum", "Demo.PrjPcb"), "rb").read().decode("latin-1")
sheetnum_saved = [_sn73_top.get(b"SheetNumber") == b"1", _sn73_child.get(b"SheetNumber") == b"2", _sn73_top.get(b"DocumentNumber") == b"1", _sn73_child.get(b"DocumentNumber") == b"2", _sn73_top.get(b"SheetTotal") == b"2" and _sn73_child.get(b"SheetTotal") == b"2", "\r\nAutoSheetNumbering=1\r\n" in _sn73_prj]
sheetnum_ok = sheetnum_saved == [True] * 6 and usn73.get("ok") is True and usn73.get("steps_done") == usn73.get("steps_total")
sheets_ok = sheets_ok and sheetnum_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and sheetnum_ok")
print("Q-073 sheetnum", sheetnum_saved, file=sys.stderr)
# QUEUE Q-460: winproject – a window with unapplied changes goes with its project, after a question (steps check all)
uwp = json.load(open(os.path.join(sys.argv[6], "ui_script_winproject.json")))
winproject_ok = uwp.get("ok") is True and uwp.get("steps_done") == uwp.get("steps_total")
sheets_ok = sheets_ok and winproject_ok
note_sheets("install_test.sh Q-460 winproject_ok")
print("Q-460 winproject", f'{uwp.get("steps_done")}/{uwp.get("steps_total")}', file=sys.stderr)
# QUEUE Q-399: entrysync – Synchronize Sheet Entries and Ports: the ports of the child sheet and the entry of the symbol
ues399 = json.load(open(os.path.join(sys.argv[6], "ui_script_entrysync.json")))
def _es399(doc, rec):
    d = open(os.path.join(sys.argv[6], "sample_entrysync", doc), "rb").read()
    recs = [r.split(b"\x00")[0] + b"|" for r in d.split(b"|RECORD=")[1:]]
    return sorted((_pm15_get(r, b"Name"), _pm15_get(r, b"IOType")) for r in recs if r.startswith(rec))
entrysync_saved = [_es399("Child.SchDoc", b"18|") == [(b"IN_POS", b"1"), (b"LIN_TX", b"2"), (b"SIG", b"3")], _es399("Top.SchDoc", b"16|") == [(b"IN_POS", b"1"), (b"LIN_TX", b"2"), (b"SIG", b"3")]]
entrysync_ok = entrysync_saved == [True] * 2 and ues399.get("ok") is True and ues399.get("steps_done") == ues399.get("steps_total")
sheets_ok = sheets_ok and entrysync_ok
note_sheets("install_test.sh Q-399 entrysync_ok")
print("Q-399 entrysync", entrysync_saved, ues399.get("steps_done"), "/", ues399.get("steps_total"), file=sys.stderr)
# QUEUE Q-493: makepcblib – Make PCB Library: Demo.PcbLib with the two footprints of the board, in the project once
umf493 = json.load(open(os.path.join(sys.argv[6], "ui_script_makepcblib.json")))
_mf493 = [open(os.path.join(sys.argv[6], "sample_makepcblib", f), "rb").read() for f in ("Demo.PcbLib", "Demo.PrjPcb")]
makepcblib_saved = [_mf493[0].count(b"|PATTERN=R0603|"), _mf493[0].count(b"|PATTERN=MH|"), _mf493[1].count(b"DocumentPath=Demo.PcbLib")]
makepcblib_ok = makepcblib_saved == [1, 1, 1] and umf493.get("ok") is True and umf493.get("steps_done") == umf493.get("steps_total")
sheets_ok = sheets_ok and makepcblib_ok
note_sheets("install_test.sh Q-493 makepcblib_ok")
print("Q-493 makepcblib", makepcblib_saved, umf493.get("steps_done"), "/", umf493.get("steps_total"), file=sys.stderr)
# QUEUE Q-382: sheetfrom – a sheet symbol made from Child.SchDoc and the sheet Power.SchDoc made from a sheet symbol
usf382 = json.load(open(os.path.join(sys.argv[6], "ui_script_sheetfrom.json")))
def _sf382(doc, rec):
    d = open(os.path.join(sys.argv[6], "sample_sheetfrom", doc), "rb").read()
    recs = [r.split(b"\x00")[0] + b"|" for r in d.split(b"|RECORD=")[1:]]
    return sorted((_pm15_get(r, b"Name"), _pm15_get(r, b"IOType")) for r in recs if r.startswith(rec))
sheetfrom_saved = [_sf382("Power.SchDoc", b"18|") == [(b"IN_POS", b"1"), (b"LIN_TX", b"2")], _sf382("Top.SchDoc", b"16|") == [(b"IN_POS", b"1"), (b"LIN_TX", b"2"), (b"SIG", b"3")], b"DocumentPath=Power.SchDoc" in open(os.path.join(sys.argv[6], "sample_sheetfrom", "Demo.PrjPcb"), "rb").read()]
sheetfrom_ok = sheetfrom_saved == [True] * 3 and usf382.get("ok") is True and usf382.get("steps_done") == usf382.get("steps_total")
sheets_ok = sheets_ok and sheetfrom_ok
note_sheets("install_test.sh Q-382 sheetfrom_ok")
print("Q-382 sheetfrom", sheetfrom_saved, usf382.get("steps_done"), "/", usf382.get("steps_total"), file=sys.stderr)
# QUEUE Q-488: makeschlib – Make Schematic Library: Demo.SchLib with the one component of the sheets, in the project once
uml488 = json.load(open(os.path.join(sys.argv[6], "ui_script_makeschlib.json")))
_ml488 = [open(os.path.join(sys.argv[6], "sample_makeschlib", f), "rb").read() for f in ("Demo.SchLib", "Demo.PrjPcb")]
makeschlib_saved = [_ml488[0].count(b"|LIBREFERENCE=RES|"), _ml488[0].count(b"|TEXT=R?|"), _ml488[1].count(b"DocumentPath=Demo.SchLib")]
makeschlib_ok = makeschlib_saved == [1, 1, 1] and uml488.get("ok") is True and uml488.get("steps_done") == uml488.get("steps_total")
sheets_ok = sheets_ok and makeschlib_ok
note_sheets("install_test.sh Q-488 makeschlib_ok")
print("Q-488 makeschlib", makeschlib_saved, uml488.get("steps_done"), "/", uml488.get("steps_total"), file=sys.stderr)
# QUEUE Q-017: wire modes on Top.SchDoc (file units of 10 mil) – 45 Degree End wire with the last segment undone, an
# Any Angle wire and an Auto Wire routed orthogonally round the sheet symbol (100..300 x 400..500)
uwm17 = json.load(open(os.path.join(sys.argv[6], "ui_script_wiremode.json")))
_wm17 = open(os.path.join(sys.argv[6], "sample_wiremode", "Top.SchDoc"), "rb").read()
_wm17_recs = [r.split(b"\x00")[0] + b"|" for r in _wm17.split(b"|RECORD=")[1:]]
def _wm17_pts(r):
    n = int(_pm15_get(r, b"LocationCount") or 0)
    return [(int(_pm15_get(r, b"X%d" % i) or 0), int(_pm15_get(r, b"Y%d" % i) or 0)) for i in range(1, n + 1)]
_wm17_wires = [_wm17_pts(r) for r in _wm17_recs if r.startswith(b"27|")]
_wm17_auto = next((w for w in _wm17_wires if w[:1] == [(50, 450)] and w[-1:] == [(350, 470)]), [])
def _wm17_cuts(a, b):
    return max(a[0], b[0]) >= 100 and min(a[0], b[0]) <= 300 and max(a[1], b[1]) >= 400 and min(a[1], b[1]) <= 500
wiremode_saved = [[(600, 600), (620, 620), (650, 620)] in _wm17_wires, [(600, 750), (670, 780)] in _wm17_wires, len(_wm17_auto) >= 3 and all(a[0] == b[0] or a[1] == b[1] for a, b in zip(_wm17_auto, _wm17_auto[1:])) and not any(_wm17_cuts(a, b) for a, b in zip(_wm17_auto, _wm17_auto[1:]))]
wiremode_ok = wiremode_saved == [True] * 3 and uwm17.get("ok") is True and uwm17.get("steps_done") == uwm17.get("steps_total")
sheets_ok = sheets_ok and wiremode_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and wiremode_ok")
print("Q-017 wiremode", wiremode_saved, _wm17_auto, file=sys.stderr)
# QUEUE Q-477: wireend on Child.SchDoc (file units of 10 mil) – the wires ended by a pin end, by another wire and by Esc,
# two wires joined at their ends
uwe477 = json.load(open(os.path.join(sys.argv[6], "ui_script_wireend.json")))
_we477 = open(os.path.join(sys.argv[6], "sample_wireend", "Child.SchDoc"), "rb").read()
_we477_wires = [_wm17_pts(r.split(b"\x00")[0] + b"|") for r in _we477.split(b"|RECORD=")[1:] if r.startswith(b"27|")]
_we477_ends = [(w[0], w[-1]) for w in _we477_wires if w]
wireend_saved = [e in _we477_ends for e in [((400, 300), (300, 340)), ((400, 150), (400, 200)), ((600, 100), (650, 100)), ((600, 150), (700, 150))]] + [len(_we477_wires) == 6]
wireend_ok = wireend_saved == [True] * 5 and uwe477.get("ok") is True and uwe477.get("steps_done") == uwe477.get("steps_total")
sheets_ok = sheets_ok and wireend_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and wireend_ok")
print("Q-477 wireend", wireend_saved, _we477_ends, file=sys.stderr)
# QUEUE Q-018: auto-junctions with Break Wires At Autojunctions on Top.SchDoc (file units of 10 mil) – stub B's junction
# (no Locked key) cut the SIG wire, stub A was deleted with its junction and the halves joined again
uaj18 = json.load(open(os.path.join(sys.argv[6], "ui_script_autojunc.json")))
_aj18 = open(os.path.join(sys.argv[6], "sample_autojunc", "Top.SchDoc"), "rb").read()
_aj18_recs = [r.split(b"\x00")[0] + b"|" for r in _aj18.split(b"|RECORD=")[1:]]
_aj18_wires = [_wm17_pts(r) for r in _aj18_recs if r.startswith(b"27|")]
_aj18_auto = sorted((int(_pm15_get(r, rb"Location\.X") or 0), int(_pm15_get(r, rb"Location\.Y") or 0)) for r in _aj18_recs if r.startswith(b"29|") and _pm15_get(r, b"Locked") != b"T")
autojunc_saved = [_aj18_auto == [(450, 450)], [(300, 450), (450, 450)] in _aj18_wires, [(450, 450), (500, 450)] in _aj18_wires, [(450, 450), (450, 350)] in _aj18_wires, not any((350, 350) in w for w in _aj18_wires)]
autojunc_ok = autojunc_saved == [True] * 5 and uaj18.get("ok") is True and uaj18.get("steps_done") == uaj18.get("steps_total")
sheets_ok = sheets_ok and autojunc_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and autojunc_ok")
print("Q-018 autojunc", autojunc_saved, _aj18_auto, _aj18_wires, file=sys.stderr)
# QUEUE Q-379: an embedded sheet face is a Type0 / Identity-H font – base name, glyph id -> width (/W) and glyph id ->
# text (ToUnicode) of page resource `res`; a text row `<glyph ids> Tj` reads back through that map (as a PDF reader extracts it)
def _pdf_t0(pdf, res):
    m = _re.search(rb"/" + res + rb" (\d+) 0 R", pdf)
    f = _re.search(rb"\n" + m.group(1) + rb" 0 obj\n<< /Type /Font /Subtype /Type0 /BaseFont /(\S+) /Encoding /Identity-H /DescendantFonts \[(\d+) 0 R\] /ToUnicode (\d+) 0 R >>", pdf) if m else None
    if not f:
        return b"", {}, {}
    c = _re.search(rb"\n" + f.group(2) + rb" 0 obj\n<<[^\n]*/W \[((?:\s*\d+ \[\d+\])*)\s*\] /CIDToGIDMap", pdf)
    w = {int(g): int(v) for g, v in _re.findall(rb"(\d+) \[(\d+)\]", c.group(1))} if c else {}
    u = _re.search(rb"\n" + f.group(3) + rb" 0 obj\n<< /Length \d+ >>\nstream\n(.*?)endstream", pdf, _re.S)
    t = {int(g, 16): chr(int(v, 16)) for g, v in _re.findall(rb"<([0-9A-F]{4})> <([0-9A-F]{4})>", u.group(1))} if u else {}
    return f.group(1), w, t
def _pdf_t0_text(font, line):
    a, b = line.rfind(b"<"), line.rfind(b"> Tj ET")
    h = line[a + 1:b] if 0 <= a < b else b""
    return "".join(font[2].get(int(h[i:i + 4], 16), "?") for i in range(0, len(h) - 3, 4))
def _pdf_t0_row(pdf, text):
    return next((x for x in pdf.split(b"\n") if x.startswith(b"BT /T") and _pdf_t0_text(_pdf_t0(pdf, x.split(b" ")[1][1:]), x) == text), b"")
# the text of a text row – literal `Tm (text) Tj ET` (base-14 font) or `Tm <glyph ids> Tj ET` (embedded Type0 face,
# read back through its ToUnicode map); None for any other line (QUEUE Q-379)
_pdf_t0_cache = {}
def _pdf_row_text(pdf, line):
    if not line.startswith(b"BT /"):
        return None
    if line.endswith(b") Tj ET") and b" Tm (" in line:
        return line.split(b" Tm (", 1)[1][:-7].decode("latin-1")
    if line.endswith(b"> Tj ET") and b" Tm <" in line:
        k = (hash(pdf), line.split(b" ")[1][1:])
        if k not in _pdf_t0_cache:
            _pdf_t0_cache[k] = _pdf_t0(pdf, k[1])
        return _pdf_t0_text(_pdf_t0_cache[k], line)
    return None
# QUEUE Q-020: R1's designator on Child.SchDoc made Bold + Italic + Underline in Properties (the painter counted each
# style), saved – its FontID entry in the sheet font table has Bold / Italic / Underline – and File › Smart PDF… wrote it
# with the embedded bold face of the sheet font (Arimo / Arial Bold, QUEUE Q-055), sheared for italic (text matrix
# c = 0.25 × d), and an underline path right after it
ufs20 = json.load(open(os.path.join(sys.argv[6], "ui_script_fontstyle.json")))
_fs20 = open(os.path.join(sys.argv[6], "sample_fontstyle", "Child.SchDoc"), "rb").read()
_fs20_recs = [r.split(b"\x00")[0] + b"|" for r in _fs20.split(b"|RECORD=")[1:]]
_fs20_r1 = next((r for r in _fs20_recs if r.startswith(b"34|") and b"|Text=R1|" in r), b"")
_fs20_m = _re.search(rb"\|FontID=(\d+)\|", _fs20_r1)
_fs20_id = _fs20_m.group(1).decode() if _fs20_m else "?"
_fs20_hdr = next((r for r in _fs20_recs if r.startswith(b"31|")), b"")
_fs20_pp = os.path.join(sys.argv[6], "sample_fontstyle", "Project Outputs for Demo", "PDF", "Demo.pdf")
_fs20_pdf = open(_fs20_pp, "rb").read() if os.path.exists(_fs20_pp) else b""
_fs20_l = _fs20_pdf.split(b"\n")
_fs20_r = _pdf_t0_row(_fs20_pdf, "R1")
_fs20_k = _fs20_l.index(_fs20_r) if _fs20_r else -1
_fs20_tm = [float(v) for v in _fs20_l[_fs20_k].split(b" Tf ")[1].split()[:4]] if _fs20_k >= 0 else [0, 0, 0, 0]
fontstyle_saved = [all(("|%s%s=T|" % (k, _fs20_id)).encode() in _fs20_hdr for k in ("Bold", "Italic", "Underline")), _fs20_k >= 0, _fs20_k >= 0 and any(x.endswith(b" l S") for x in _fs20_l[_fs20_k + 1:_fs20_k + 4]), _fs20_tm[3] > 0 and abs(_fs20_tm[2] - 0.25 * _fs20_tm[3]) < 1e-3 and _re.search(rb"/BaseFont /(Arimo|Arial)[-\w]*Bold", _fs20_pdf) is not None]
fontstyle_ok = fontstyle_saved == [True] * 4 and ufs20.get("ok") is True and ufs20.get("steps_done") == ufs20.get("steps_total")
sheets_ok = sheets_ok and fontstyle_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and fontstyle_ok")
print("Q-020 fontstyle", fontstyle_saved, _fs20_id, file=sys.stderr)
# QUEUE Q-021: Edit › Duplicate / Ctrl+R on Child.SchDoc (file units of 10 mil) – two stamped copies of the note at
# 50,50 and 50,150 next to the original at 600,300; R1 duplicated, turned by Space, placed at 450,150 with its own UniqueID
usd21 = json.load(open(os.path.join(sys.argv[6], "ui_script_sheetdup.json")))
_sd21 = open(os.path.join(sys.argv[6], "sample_sheetdup", "Child.SchDoc"), "rb").read()
_sd21_recs = [r.split(b"\x00")[0] + b"|" for r in _sd21.split(b"|RECORD=")[1:]]
_sd21_xy = lambda r: (int(_pm15_get(r, rb"Location\.X") or 0), int(_pm15_get(r, rb"Location\.Y") or 0))
_sd21_notes = sorted(_sd21_xy(r) for r in _sd21_recs if r.startswith(b"28|"))
_sd21_parts = [r for r in _sd21_recs if r.startswith(b"1|")]
_sd21_copy = next((r for r in _sd21_parts if _sd21_xy(r) == (450, 150)), b"")
sheetdup_saved = [_sd21_notes == [(50, 50), (50, 150), (600, 300)], len(_sd21_parts) == 2, _pm15_get(_sd21_copy, b"Orientation") == b"1", _pm15_get(_sd21_copy, b"UniqueID") not in (None, b"ABCDEFGH"),
                  # Q-466: the texts of the turned copy at their automatic places, level
                  all(any(_sd21_xy(r) == at and r.startswith(rec) and text in r and b"|Orientation=" not in r for r in _sd21_recs)
                      for rec, text, at in ((b"34|", b"|Text=R1|", (430, 160)), (b"41|", b"|Text=10k|", (430, 130))))]
sheetdup_ok = sheetdup_saved == [True] * 5 and usd21.get("ok") is True and usd21.get("steps_done") == usd21.get("steps_total")
sheets_ok = sheets_ok and sheetdup_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and sheetdup_ok")
print("Q-021 sheetdup", sheetdup_saved, _sd21_notes, file=sys.stderr)
# QUEUE Q-056: Place › Power Port GND / VCC presets + Properties › Style on Child.SchDoc (file units of 10 mil) – GND at
# 500,150 pointing down (Orientation=3) changed to Earth (Style=6), VCC at 580,150 Bar (Style=2) pointing up (Orientation=1)
upw56 = json.load(open(os.path.join(sys.argv[6], "ui_script_pwrstyle.json")))
_pw56 = open(os.path.join(sys.argv[6], "sample_pwrstyle", "Child.SchDoc"), "rb").read()
_pw56_recs = [r.split(b"\x00")[0] + b"|" for r in _pw56.split(b"|RECORD=")[1:]]
_pw56_xy = lambda r: (int(_pm15_get(r, rb"Location\.X") or 0), int(_pm15_get(r, rb"Location\.Y") or 0))
_pw56_gnd = next((r for r in _pw56_recs if r.startswith(b"17|") and _pw56_xy(r) == (500, 150)), b"")
_pw56_vcc = next((r for r in _pw56_recs if r.startswith(b"17|") and _pw56_xy(r) == (580, 150)), b"")
pwrstyle_saved = [_pm15_get(_pw56_gnd, b"Text") == b"GND", _pm15_get(_pw56_gnd, b"Style") == b"6", _pm15_get(_pw56_gnd, b"Orientation") == b"3", _pm15_get(_pw56_vcc, b"Text") == b"VCC", _pm15_get(_pw56_vcc, b"Style") == b"2", _pm15_get(_pw56_vcc, b"Orientation") == b"1"]
pwrstyle_ok = pwrstyle_saved == [True] * 6 and upw56.get("ok") is True and upw56.get("steps_done") == upw56.get("steps_total")
sheets_ok = sheets_ok and pwrstyle_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and pwrstyle_ok")
print("Q-056 pwrstyle", pwrstyle_saved, file=sys.stderr)
# QUEUE Q-069 (milestone M1): the m1_small_board scenario built M1/M1.PrjPcb beside the sample with Sheet1.SchDoc (20 RES
# R1…R20 in a 4 x 5 grid, 16 wires, the net labels NetLabel2…4 left after the jump + Delete, GND at x 130 / VCC at x 450
# on rows 450 / 360 / 270 / 180 – file units of 10 mil) and PCB1.PcbDoc, both in the project; the report's
# "M1 step <n> PASS / BLOCKED <Q-id>" lines become M1_status.md (one line per step, FAIL for a step not reached)
import datetime
um1 = json.load(open(os.path.join(sys.argv[6], "ui_script_m1_small_board.json")))
_m1d = os.path.join(sys.argv[6], "sample_m1", "M1")
_m1p = os.path.join(_m1d, "Sheet1.SchDoc")
_m1 = open(_m1p, "rb").read() if os.path.isfile(_m1p) else b""
_m1_recs = [r.split(b"\x00")[0] + b"|" for r in _m1.split(b"|RECORD=")[1:]]
_m1_xy = lambda r: (int(_pm15_get(r, rb"Location\.X") or 0), int(_pm15_get(r, rb"Location\.Y") or 0))
_m1_res = sorted(_m1_xy(r) for r in _m1_recs if r.startswith(b"1|") and _pm15_get(r, b"LibReference") == b"RES")
_m1_des = sorted((_pm15_get(r, b"Text") or b"").decode() for r in _m1_recs if r.startswith(b"34|"))
# Q-070 (M1 step 4, Annotate with Up Then Across): the designator next to the resistor in column c (x 150 … 430) and
# row r from the bottom (y 180 … 450) is R(4c + r + 1)
_m1_near = lambda d: min(_m1_res, key=lambda q: abs(q[0] - _m1_xy(d)[0]) + abs(q[1] - _m1_xy(d)[1])) if _m1_res else (0, 0)
_m1_ann = sorted(((_pm15_get(r, b"Text") or b"").decode(), _m1_near(r)) for r in _m1_recs if r.startswith(b"34|"))
_m1_ann_want = sorted((f"R{4 * c + r + 1}", (x, y)) for c, x in enumerate((150, 220, 290, 360, 430)) for r, y in enumerate((180, 270, 360, 450)))
_m1_lbl = sorted((_pm15_get(r, b"Text") or b"").decode() for r in _m1_recs if r.startswith(b"25|"))
_m1_pp = sorted(((_pm15_get(r, b"Text") or b"").decode(),) + _m1_xy(r) for r in _m1_recs if r.startswith(b"17|"))
_m1_prj = open(os.path.join(_m1d, "M1.PrjPcb"), "rb").read() if os.path.isfile(os.path.join(_m1d, "M1.PrjPcb")) else b""
_m1b = open(os.path.join(_m1d, "PCB1.PcbDoc"), "rb").read() if os.path.isfile(os.path.join(_m1d, "PCB1.PcbDoc")) else b""
m1_saved = [_m1_res == sorted((x, y) for x in (150, 220, 290, 360, 430) for y in (450, 360, 270, 180)),
            _m1_des == sorted(f"R{i}" for i in range(1, 21)) and _m1_ann == _m1_ann_want,
            sum(1 for r in _m1_recs if r.startswith(b"27|")) == 16,
            _m1_lbl == ["NetLabel2", "NetLabel3", "NetLabel4"],
            _m1_pp == sorted([("GND", 130, y) for y in (450, 360, 270, 180)] + [("VCC", 450, y) for y in (450, 360, 270, 180)]),
            os.path.isfile(os.path.join(_m1d, "PCB1.PcbDoc")),
            b"DocumentPath=Sheet1.SchDoc\r\n" in _m1_prj and b"DocumentPath=PCB1.PcbDoc\r\n" in _m1_prj,
            # Q-071 (M1 step 10): the 0.5 mm grid and the two pads at (2000,2000) / (2500,2000) mil snapped to 0.5 mm =
            # (51, 51) / (63.5, 51) mm, Multi-Layer (74 at 13 bytes before X / Y)
            b"|GR0_GSX=196850.393701|" in _m1b and all(any(i >= 13 and _m1b[i - 13] == 74 for i in (m.start() for m in _re.finditer(_re.escape(_st.pack("<2i", x, 20078740)), _m1b))) for x in (20078740, 25000000)),
            # Q-044 (M1 step 6): the 20 resistors transferred through the Engineering Change Order window – 20
            # component records with footprint R0603 of Sample.PcbLib, each linked to its sheet part, and 18 nets
            _m1b.count(b"|PATTERN=R0603|") == 20 and _m1b.count(b"|SOURCEFOOTPRINTLIBRARY=Sample.PcbLib|") == 20 and len(set(_re.findall(rb"\|SOURCEUNIQUEID=\\([A-Z]{8})\|", _m1b))) == 20 and _m1b.count(b"|NAME=") >= 18]
# Q-043 (M1 step 7): Design › Board Shape › Redefine Board Shape – the board record's outline is 50 x 40 mm at (40, 40) mm
_m1_shape = _q43_board_record(os.path.join(_m1d, "PCB1.PcbDoc"))
m1_saved.append(all(k in _m1_shape for k in ("|VX0=1574.8031mil|VY0=1574.8031mil|", "|VX1=3543.3071mil|VY1=1574.8031mil|", "|VX2=3543.3071mil|VY2=3149.6063mil|", "|VX3=1574.8031mil|VY3=3149.6063mil|")) and "|VX5=" not in _m1_shape)
m1_ok = m1_saved == [True] * 10 and um1.get("ok") is True and um1.get("steps_done") == um1.get("steps_total")
sheets_ok = sheets_ok and m1_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and m1_ok")
# Q-072: step 16 = m1_autosave (auto-saved PCB1, then a kill) + m1_recover (restores it and logs step 16) – their
# steps count for the status table too; saved: PCB1.PcbDoc has the third pad (3000,2000) mil → (76, 51) mm and the
# replaced file is kept as .tracetium-recovery/PCB1.PcbDoc.before-restore
um1a = json.load(open(os.path.join(sys.argv[6], "ui_script_m1_autosave.json")))
um1r = json.load(open(os.path.join(sys.argv[6], "ui_script_m1_recover.json")))
_m1r_saved = [os.path.isfile(os.path.join(_m1d, ".tracetium-recovery", "PCB1.PcbDoc.before-restore")),
              any(i >= 13 and _m1b[i - 13] == 74 for i in (m.start() for m in _re.finditer(_re.escape(_st.pack("<2i", 29921260, 20078740)), _m1b)))]
m1r_ok = _m1r_saved == [True, True] and all(u.get("ok") is True and u.get("steps_done") == u.get("steps_total") for u in (um1a, um1r))
sheets_ok = sheets_ok and m1r_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and m1r_ok")
print("Q-072 m1_recover", _m1r_saved, file=sys.stderr)
_m1_steps = (um1.get("steps") or []) + (um1a.get("steps") or []) + (um1r.get("steps") or [])
_m1_fail = next((f'{st.get("path")}: {st.get("detail")}' for st in _m1_steps if not st.get("ok")), "step not reached")
_m1_lines = []
for _m1n in range(1, 17):
    _m1h = next((m for m in (_re.match(r"^M1 step " + str(_m1n) + r" (PASS|BLOCKED \S+) – (.*)$", st.get("path") or "") for st in _m1_steps if st.get("ok")) if m), None)
    _m1_lines.append(f"| {_m1n} | {_m1h.group(1)} | {_m1h.group(2)} |" if _m1h else f"| {_m1n} | FAIL | {_m1_fail} |")
open(os.path.join(sys.argv[6], "M1_status.md"), "w", encoding="utf-8", newline="\n").write(
    f"# M1 status – build {um1.get('version')} ({um1.get('os')}), {datetime.datetime.now(datetime.timezone.utc).strftime('%Y-%m-%dT%H:%MZ')}, saved files {'OK' if m1_saved == [True] * 10 else m1_saved}\n\n| # | state | step |\n|---|---|---|\n" + "\n".join(_m1_lines) + "\n")
print("Q-069 m1_small_board", m1_saved, file=sys.stderr)
# QUEUE Q-071: boardgrid – the saved board record holds the 0.5 mm global grid (GR1_GSX = 0.5 mm in 1e-4 mil; GR<n> in
# priority order as RefEDA writes them, N-055: the global grid last) and the local grid "New Cartesian Grid" (GR0_), Pads6 the two new pads: a second Multi-Layer (74) pad at the GND pad (300,900)
# mil on net index 0 (GND) and one at (30,10) mm; geometry block: layer byte 13 and net u16 10 bytes before X / Y
ubg = json.load(open(os.path.join(sys.argv[6], "ui_script_boardgrid.json")))
_bg = open(os.path.join(sys.argv[6], "sample_boardgrid", "Demo.PcbDoc"), "rb").read()
_bg_at = lambda x, y: [m.start() for m in _re.finditer(_re.escape(_st.pack("<2i", x, y)), _bg)]
_bg_gnd = [i for i in _bg_at(3000000, 9000000) if i >= 13 and _bg[i - 13] == 74 and _st.unpack("<H", _bg[i - 10:i - 8])[0] == 0]
_bg_new = [i for i in _bg_at(11811024, 3937008) if i >= 13 and _bg[i - 13] == 74]
boardgrid_saved = [b"|GR1_GSX=196850.393701|" in _bg, b"|GR0_NAME=New Cartesian Grid|" in _bg, len(_bg_gnd), len(_bg_new)]
boardgrid_ok = boardgrid_saved == [True, True, 2, 1] and ubg.get("ok") is True and ubg.get("steps_done") == ubg.get("steps_total")
sheets_ok = sheets_ok and boardgrid_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and boardgrid_ok")
print("Q-071 boardgrid", boardgrid_saved, file=sys.stderr)
# QUEUE Q-075: boardguides – the saved board record holds the polar grid (GR0_TYPE=PolarGrid, RSTEP 2 mm =
# 787402 file units after the pick on the 0.1 mm grid), the one guide left (GU0 horizontal line, no GU1), the global
# grid at 0.5 mm with its fine level drawn as Lines (DRAWMODE 0); R1's Components6 record a rotation between 200 and
# 230 degrees (dropped at (28,22) mm, turned along the radius from the polar origin (40,30) mm: about 214); Pads6 one
# Multi-Layer pad at (12, 7.3) mm (on the guide)
ubgd = json.load(open(os.path.join(sys.argv[6], "ui_script_boardguides.json")))
_gd = open(os.path.join(sys.argv[6], "sample_boardguides", "Demo.PcbDoc"), "rb").read()
_gd_rs = _re.search(rb"\|GR0_RSTEP=([0-9.]+)\|", _gd)
_gd_rec = _re.search(rb"[^\x00]*\|SOURCEDESIGNATOR=R1\|[^\x00]*", _gd)
_gd_r1 = _re.search(rb"\|ROTATION=\s?([0-9.E+\-]+)\|", _gd_rec.group(0)) if _gd_rec else None
_gd_rot = float(_gd_r1.group(1)) if _gd_r1 else -1.0
_gd_pad = [m.start() for m in _re.finditer(_re.escape(_st.pack("<2i", 4724409, 2874016)), _gd) if m.start() >= 13 and _gd[m.start() - 13] == 74]
boardguides_saved = [b"|GR0_TYPE=PolarGrid|" in _gd, bool(_gd_rs) and 787400.0 <= float(_gd_rs.group(1)) <= 787404.0, b"|GU0_TYPE=Line|" in _gd and b"|GU0_X1=-99999mil|" in _gd and b"|GU0_X2=99999mil|" in _gd and b"|GU1_" not in _gd, b"|GR1_GSX=196850.393701|" in _gd and b"|GR1_DRAWMODE=0|" in _gd, 200.0 < _gd_rot < 230.0, len(_gd_pad)]
boardguides_ok = boardguides_saved == [True, True, True, True, True, 1] and ubgd.get("ok") is True and ubgd.get("steps_done") == ubgd.get("steps_total")
sheets_ok = sheets_ok and boardguides_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and boardguides_ok")
print("Q-075 boardguides", boardguides_saved, _gd_rot, file=sys.stderr)
# QUEUE Q-055: R1's designator on Child.SchDoc (sheet font Arial) set to Properties › Font Times New Roman (the ui-script
# checked the face drawn and its width against the embedded face), saved – its FontID entry names Times New Roman – and
# File › Smart PDF… set R1 with an embedded TrueType face (Tinos / Times New Roman, FontFile2, Times digit width 500;
# Type0 / Identity-H, R1 read back through its ToUnicode map, QUEUE Q-379)
usf55 = json.load(open(os.path.join(sys.argv[6], "ui_script_sheetfont.json")))
_sf55 = open(os.path.join(sys.argv[6], "sample_sheetfont", "Child.SchDoc"), "rb").read()
_sf55_recs = [r.split(b"\x00")[0] + b"|" for r in _sf55.split(b"|RECORD=")[1:]]
_sf55_r1 = next((r for r in _sf55_recs if r.startswith(b"34|") and b"|Text=R1|" in r), b"")
_sf55_m = _re.search(rb"\|FontID=(\d+)\|", _sf55_r1)
_sf55_id = _sf55_m.group(1).decode() if _sf55_m else "?"
_sf55_hdr = next((r for r in _sf55_recs if r.startswith(b"31|")), b"")
_sf55_pp = os.path.join(sys.argv[6], "sample_sheetfont", "Project Outputs for Demo", "PDF", "Demo.pdf")
_sf55_pdf = open(_sf55_pp, "rb").read() if os.path.exists(_sf55_pp) else b""
_sf55_line = _pdf_t0_row(_sf55_pdf, "R1")
_sf55_base, _sf55_w, _sf55_t = _pdf_t0(_sf55_pdf, _sf55_line.split(b" ")[1][1:]) if _sf55_line else (b"", {}, {})
_sf55_digits = [_sf55_w.get(next((g for g, ch in _sf55_t.items() if ch == d), -1)) for d in "0123456789"]
sheetfont_saved = [("|FontName%s=Times New Roman|" % _sf55_id).encode() in _sf55_hdr, _sf55_line != b"", _sf55_base.startswith(b"Tinos") or _sf55_base.startswith(b"TimesNewRoman"), b"/FontFile2 " in _sf55_pdf, _sf55_digits == [500] * 10]
sheetfont_ok = sheetfont_saved == [True] * 5 and usf55.get("ok") is True and usf55.get("steps_done") == usf55.get("steps_total")
sheets_ok = sheets_ok and sheetfont_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and sheetfont_ok")
print("Q-055 sheetfont", sheetfont_saved, _sf55_id, _sf55_base, file=sys.stderr)
# gap 12: every dialog closes by Esc, the tool behind stays (steps only)
udl = json.load(open(os.path.join(sys.argv[6], "ui_script_dialogs.json")))
sheets_ok = sheets_ok and udl.get("ok") is True and udl.get("steps_done") == udl.get("steps_total")
note_sheets("install_test.sh sheets_ok = sheets_ok and udl.get(\"ok\") is True and udl.get(\"steps_done\") == udl.get(\"steps_total\")")
# gap 8 Place › Dimension › Linear: two Dimensions6 records (the sample has none), one horizontal (ANGLE 0) and one
# vertical (text at 90°), both free-point references
upd = json.load(open(os.path.join(sys.argv[6], "ui_script_placedim.json")))
_pd = open(os.path.join(sys.argv[6], "sample_placedim", "Demo.PcbDoc"), "rb").read()
placedim_saved = [_pd.count(b"|DIMENSIONKIND=1|"), _pd.count(b"|TEXT1ANGLE= 9.00000000000000E+0001|"), _pd.count(b"|REFERENCE0OBJECTSTRING=NoObject|")]
placedim_ok = placedim_saved == [2, 1, 2]
sheets_ok = sheets_ok and upd.get("ok") is True and upd.get("steps_done") == upd.get("steps_total") and placedim_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and upd.get(\"ok\") is True and upd.get(\"steps_done\") == upd.get(\"steps_total\") and placed")
# gap 8e: both placed dimensions deleted again (the first saved, so its file record is dropped) – no Dimensions6
# record left in the saved file, the save message reported 2 deleted
ude = json.load(open(os.path.join(sys.argv[6], "ui_script_dimedit.json")))
_de = open(os.path.join(sys.argv[6], "sample_dimedit", "Demo.PcbDoc"), "rb").read()
dimedit_ok = _de.count(b"|DIMENSIONKIND=") == 0
sheets_ok = sheets_ok and ude.get("ok") is True and ude.get("steps_done") == ude.get("steps_total") and dimedit_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and ude.get(\"ok\") is True and ude.get(\"steps_done\") == ude.get(\"steps_total\") and dimedi")
# gap 8e slice 2: the moved dimension's saved record – X1 7.6 + 2.5 + 0.1 = 10.2 mm, Y1 27.9 - 1.3 = 26.6 mm (only keys near
# the record start: the compound file may split a record across sectors; the other keys are covered by the kittest)
udm = json.load(open(os.path.join(sys.argv[6], "ui_script_dimmove.json")))
_dm = open(os.path.join(sys.argv[6], "sample_dimmove", "Demo.PcbDoc"), "rb").read().decode("latin-1")
_dm = _dm[_dm.find("|DIMENSIONKIND=1|"):][:4000] if "|DIMENSIONKIND=1|" in _dm else ""
def _dmv(k):
    import re
    m = re.search(r"\|" + k + r"=(-?[0-9.]+)mil\|", _dm)
    return float(m.group(1)) * 0.0254 if m else None
dimmove_saved = [_dmv("X1"), _dmv("Y1")]
dimmove_ok = all(v is not None for v in dimmove_saved) and abs(dimmove_saved[0] - 10.2) < 0.01 and abs(dimmove_saved[1] - 26.6) < 0.01
sheets_ok = sheets_ok and udm.get("ok") is True and udm.get("steps_done") == udm.get("steps_total") and dimmove_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and udm.get(\"ok\") is True and udm.get(\"steps_done\") == udm.get(\"steps_total\") and dimmov")
# gaps 8b / 8c slice 1: the moved fill is saved at (250,1000)-(450,1100) mil + 2.6 mm / -1.3 mm (clicks and the drag on
# the 0.1 mm grid → within 0.15 mm = 59055 units), nothing left at the placed position
ufm = json.load(open(os.path.join(sys.argv[6], "ui_script_freemove.json")))
_fm = open(os.path.join(sys.argv[6], "sample_freemove", "Demo.PcbDoc"), "rb").read()
_fm_q = [_st.unpack_from("<4i", _fm, i) for i in range(len(_fm) - 15)]
_fm_near = lambda w: [q for q in _fm_q if all(abs(a - b) <= 59055 for a, b in zip(q, w))]
_fm_mv = (250 * 10000 + 1023622, 1000 * 10000 - 511811, 450 * 10000 + 1023622, 1100 * 10000 - 511811)
freemove_found = [len(_fm_near(_fm_mv)) == 1, len(_fm_near((2500000, 10000000, 4500000, 11000000))) == 0]
freemove_ok = freemove_found == [True, True]
sheets_ok = sheets_ok and ufm.get("ok") is True and ufm.get("steps_done") == ufm.get("steps_total") and freemove_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and ufm.get(\"ok\") is True and ufm.get(\"steps_done\") == ufm.get(\"steps_total\") and freemo")
# gap 8b slice 2: the edited fill record – corners (6.3, 25.4) / (12.4, 27.9) mm as i32 (1e-4 mil, within 0.1 mm) directly
# followed by the rotation f64 30.0 (Fills6 body 13..29 + 29)
ufp = json.load(open(os.path.join(sys.argv[6], "ui_script_fillprops.json")))
_fp = open(os.path.join(sys.argv[6], "sample_fillprops", "Demo.PcbDoc"), "rb").read()
_fp_w = (2480315, 10000000, 4881890, 10984252)
_fp_at = [i for i in range(16, len(_fp) - 7) if _fp[i:i + 8] == _st.pack("<d", 30.0)]
fillprops_found = [i for i in _fp_at if all(abs(a - b) <= 39370 for a, b in zip(_st.unpack_from("<4i", _fp, i - 16), _fp_w))]
fillprops_ok = len(fillprops_found) == 1
sheets_ok = sheets_ok and ufp.get("ok") is True and ufp.get("steps_done") == ufp.get("steps_total") and fillprops_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and ufp.get(\"ok\") is True and ufp.get(\"steps_done\") == ufp.get(\"steps_total\") and fillpr")
# gap 8c slice 2: the edited string record – rotation f64 90.0 at Texts6 body 27, height 80 mil (800000) at body 21,
# mirror byte 1 at body 35; the text REV-B saved
usp = json.load(open(os.path.join(sys.argv[6], "ui_script_strprops.json")))
_sp = open(os.path.join(sys.argv[6], "sample_strprops", "Demo.PcbDoc"), "rb").read()
_sp_at = [i for i in range(6, len(_sp) - 8) if _sp[i:i + 8] == _st.pack("<d", 90.0)]
strprops_found = [i for i in _sp_at if _st.unpack_from("<i", _sp, i - 6)[0] == 800000 and _sp[i + 8] == 1]
strprops_ok = len(strprops_found) == 1 and b"REV-B" in _sp
sheets_ok = sheets_ok and usp.get("ok") is True and usp.get("steps_done") == usp.get("steps_total") and strprops_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and usp.get(\"ok\") is True and usp.get(\"steps_done\") == usp.get(\"steps_total\") and strpro")
# gap 8c slice 3: the placed string record – rotation f64 90.0 at Texts6 body 27 followed by the mirror byte 1 (body 35)
usk = json.load(open(os.path.join(sys.argv[6], "ui_script_strkeys.json")))
_sk = open(os.path.join(sys.argv[6], "sample_strkeys", "Demo.PcbDoc"), "rb").read()
strkeys_found = [i for i in range(6, len(_sk) - 8) if _sk[i:i + 8] == _st.pack("<d", 90.0) and _sk[i + 8] == 1]
strkeys_ok = len(strkeys_found) == 1
sheets_ok = sheets_ok and usk.get("ok") is True and usk.get("steps_done") == usk.get("steps_total") and strkeys_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and usk.get(\"ok\") is True and usk.get(\"steps_done\") == usk.get(\"steps_total\") and strkey")
uspi = json.load(open(os.path.join(sys.argv[6], "ui_script_strinplace.json")))
_spi = open(os.path.join(sys.argv[6], "sample_strinplace", "Demo.PcbDoc"), "rb").read()
strinplace_ok = b"INPL-7" in _spi
sheets_ok = sheets_ok and uspi.get("ok") is True and uspi.get("steps_done") == uspi.get("steps_total") and strinplace_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and uspi.get(\"ok\") is True and uspi.get(\"steps_done\") == uspi.get(\"steps_total\") and str")
# gap 8b slice 3: the resized fill record – corners (500,1000) / (800,1200) mil as i32 (1e-4 mil, within 0.1 mm)
ufr = json.load(open(os.path.join(sys.argv[6], "ui_script_fillresize.json")))
_fr = open(os.path.join(sys.argv[6], "sample_fillresize", "Demo.PcbDoc"), "rb").read()
_fr_w = (5000000, 10000000, 8000000, 12000000)
fillresize_found = [i for i in range(0, len(_fr) - 15) if all(abs(a - b) <= 39370 for a, b in zip(_st.unpack_from("<4i", _fr, i), _fr_w))]
fillresize_ok = len(fillresize_found) == 1
sheets_ok = sheets_ok and ufr.get("ok") is True and ufr.get("steps_done") == ufr.get("steps_total") and fillresize_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and ufr.get(\"ok\") is True and ufr.get(\"steps_done\") == ufr.get(\"steps_total\") and fillre")
# gap 8b slice 3b: the rotated resized fill – corners (475,925) / (775,1075) mil as i32 (1e-4 mil, within 0.1 mm)
ufrr = json.load(open(os.path.join(sys.argv[6], "ui_script_fillresizerot.json")))
_frr = open(os.path.join(sys.argv[6], "sample_fillresizerot", "Demo.PcbDoc"), "rb").read()
_frr_w = (4750000, 9250000, 7750000, 10750000)
fillresizerot_found = [i for i in range(0, len(_frr) - 15) if all(abs(a - b) <= 39370 for a, b in zip(_st.unpack_from("<4i", _frr, i), _frr_w))]
fillresizerot_ok = len(fillresizerot_found) == 1
sheets_ok = sheets_ok and ufrr.get("ok") is True and ufrr.get("steps_done") == ufrr.get("steps_total") and fillresizerot_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and ufrr.get(\"ok\") is True and ufrr.get(\"steps_done\") == ufrr.get(\"steps_total\") and fil")
# gap 8d slice 1: the saved board has no polygon left – the sample's only pour (NAME=GND_BOTTOM) is gone from the file
upd8 = json.load(open(os.path.join(sys.argv[6], "ui_script_polydel.json")))
_pd8 = open(os.path.join(sys.argv[6], "sample_polydel", "Demo.PcbDoc"), "rb").read()
polydel_ok = len(_pd8) > 0 and b"GND_BOTTOM" not in _pd8 and b"POLYGONTYPE=Polygon" not in _pd8
sheets_ok = sheets_ok and upd8.get("ok") is True and upd8.get("steps_done") == upd8.get("steps_total") and polydel_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and upd8.get(\"ok\") is True and upd8.get(\"steps_done\") == upd8.get(\"steps_total\") and pol")
# gap 15: the saved board holds 3 free tracks of the sample track's shape at y 600 mil and ≈5 / ≈10 mm above (797 / 994)
ust2 = json.load(open(os.path.join(sys.argv[6], "ui_script_stamp.json")))
_sp = open(os.path.join(sys.argv[6], "sample_stamp", "Demo.PcbDoc"), "rb").read()
_sp_t = sorted({_st.unpack_from("<4i", _sp, m.start()) for m in _re.finditer(b"(?=(....)(....)(....)\\2)", _sp, _re.S)})
_sp_t = [t for t in _sp_t if t[2] - t[0] == 3700000 and 0 < t[1] < 200000000]
stamp_saved = sorted(round(t[1] / 10000) for t in _sp_t)
stamp_ok = len(stamp_saved) == 3 and stamp_saved[0] == 600 and abs(stamp_saved[1] - 797) <= 4 and abs(stamp_saved[2] - 994) <= 4
sheets_ok = sheets_ok and ust2.get("ok") is True and ust2.get("steps_done") == ust2.get("steps_total") and stamp_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and ust2.get(\"ok\") is True and ust2.get(\"steps_done\") == ust2.get(\"steps_total\") and sta")
# gap 7b: the saved board holds the two pasted copies of R1 (R2, R3) next to R1 and MH1 – 4 component records
ucc = json.load(open(os.path.join(sys.argv[6], "ui_script_compclip.json")))
_cc = open(os.path.join(sys.argv[6], "sample_compclip", "Demo.PcbDoc"), "rb").read()
compclip_ok = all(b"SOURCEDESIGNATOR=" + d + b"|" in _cc for d in (b"R1", b"R2", b"R3", b"MH1")) and _cc.count(b"PATTERN=R0603") == 3
sheets_ok = sheets_ok and ucc.get("ok") is True and ucc.get("steps_done") == ucc.get("steps_total") and compclip_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and ucc.get(\"ok\") is True and ucc.get(\"steps_done\") == ucc.get(\"steps_total\") and compcl")
# QUEUE Q-022: Ctrl+V floats until a click (Esc dropped the first one), Paste Special with Duplicate designator, Alt+Insert
# on Bottom Layer, Ctrl+R stamped two components – the file holds five R0603 records, R1 twice, R2, R3 and R4
ups22 = json.load(open(os.path.join(sys.argv[6], "ui_script_pastespec.json")))
_ps22 = open(os.path.join(sys.argv[6], "sample_pastespec", "Demo.PcbDoc"), "rb").read()
pastespec_saved = [_ps22.count(b"PATTERN=R0603") == 5, _ps22.count(b"SOURCEDESIGNATOR=R1|") == 2] + [b"SOURCEDESIGNATOR=" + d + b"|" in _ps22 for d in (b"R2", b"R3", b"R4")]
pastespec_ok = pastespec_saved == [True] * 5 and ups22.get("ok") is True and ups22.get("steps_done") == ups22.get("steps_total")
sheets_ok = sheets_ok and pastespec_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and pastespec_ok")
print("Q-022 pastespec", pastespec_saved, file=sys.stderr)
# QUEUE Q-506: Paste Array - three copies of R1 in a line and four in a circle are in the saved board, each one once
upa506 = json.load(open(os.path.join(sys.argv[6], "ui_script_pastearray.json")))
_pa506 = open(os.path.join(sys.argv[6], "sample_pastearray", "Demo.PcbDoc"), "rb").read()
pastearray_saved = [_pa506.count(b"PATTERN=R0603") == 8] + [_pa506.count(b"SOURCEDESIGNATOR=R%d|" % n) == 1 for n in range(1, 9)]
pastearray_ok = pastearray_saved == [True] * 9 and upa506.get("ok") is True and upa506.get("steps_done") == upa506.get("steps_total")
sheets_ok = sheets_ok and pastearray_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and pastearray_ok")
print("Q-506 pastearray", pastearray_saved, file=sys.stderr)
# QUEUE Q-059: Paste Special › Add to component class put R1's copy R2 into the sample's class Passives (members
# M0=R1, M1=R2); the track with net SIG pasted into a new board with Keep net name created the net SIG there
upc = json.load(open(os.path.join(sys.argv[6], "ui_script_pasteclass.json")))
_pc = open(os.path.join(sys.argv[6], "sample_pasteclass", "Demo.PcbDoc"), "rb").read()
_pcn_p = os.path.join(sys.argv[6], "sample_pasteclass", "PCB1.PcbDoc")
_pcn = open(_pcn_p, "rb").read() if os.path.exists(_pcn_p) else b""
pasteclass_saved = [b"SOURCEDESIGNATOR=R2|" in _pc, b"|NAME=Passives|" in _pc, b"|M0=R1|M1=R2|" in _pc, b"|NAME=SIG|" in _pcn]
pasteclass_ok = pasteclass_saved == [True] * 4 and upc.get("ok") is True and upc.get("steps_done") == upc.get("steps_total")
sheets_ok = sheets_ok and pasteclass_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and pasteclass_ok")
print("Q-059 pasteclass", pasteclass_saved, file=sys.stderr)
# QUEUE Q-041 (rules + DRC): the Rules editor saved its new rule (record Width_1: priority 2 of 3 Width rules, the
# custom query, the typed maximum) as an 8th record; the Design Rule Checker saved the Online list without Width
# (ordinal 2; the Batch list keeps it) and wrote the report page that names every rule of the board; a DRC row and an
# ERC row jump to their place; the online check lists and marks a violation made by a drag and forgets it on undo
uq41r = json.load(open(os.path.join(sys.argv[6], "ui_script_rulesedit.json")))
_q41r = open(os.path.join(sys.argv[6], "sample_rulesedit", "Demo.PcbDoc"), "rb").read()
rulesedit_saved = [b"|NAME=Width_1|ENABLED=TRUE|PRIORITY=2|" in _q41r, b"MAXLIMIT=19.685mil" in _q41r, b"SCOPE1EXPRESSION=InNet('SIG') Or InNet('GND')|" in _q41r, _q41r.count(b"|UNIQUEID=") == 8]
uq41d = json.load(open(os.path.join(sys.argv[6], "ui_script_drcdialog.json")))
def _cfb_stream(path, want):
    # CI fix (desktop / rust RED since 929c91db): read ONE stream of a compound file (storage/stream path) – a record that crosses a
    # sector boundary is not contiguous in the raw file bytes
    b = open(path, "rb").read()
    u32 = lambda o: int.from_bytes(b[o:o + 4], "little")
    ss = 1 << int.from_bytes(b[30:32], "little")
    mss = 1 << int.from_bytes(b[32:34], "little")
    sec = lambda n: b[ss * (n + 1):ss * (n + 2)]
    difat = [u32(76 + 4 * i) for i in range(109)]
    nxt, left = u32(68), u32(72)
    while left and nxt < 0xFFFFFFFA:
        s = sec(nxt)
        difat += [int.from_bytes(s[i:i + 4], "little") for i in range(0, ss - 4, 4)]
        nxt, left = int.from_bytes(s[ss - 4:], "little"), left - 1
    fat = []
    for d in difat[:u32(44)]:
        s = sec(d)
        fat += [int.from_bytes(s[i:i + 4], "little") for i in range(0, ss, 4)]
    def chain(start, table):
        out, s = [], start
        while s < 0xFFFFFFFA and len(out) <= len(table):
            out.append(s)
            s = table[s]
        return out
    dirb = b"".join(sec(s) for s in chain(u32(48), fat))
    ents = []
    for i in range(0, len(dirb), 128):
        e = dirb[i:i + 128]
        n = int.from_bytes(e[64:66], "little")
        ents.append((e[:max(n - 2, 0)].decode("utf-16-le", "replace"), e[66], int.from_bytes(e[68:72], "little"), int.from_bytes(e[72:76], "little"), int.from_bytes(e[76:80], "little"), int.from_bytes(e[116:120], "little"), int.from_bytes(e[120:124], "little")))
    def kids(i):
        out, todo = [], [ents[i][4]]
        while todo:
            k = todo.pop()
            if k < len(ents) and k < 0xFFFFFFFA:
                out.append(k)
                todo += [ents[k][2], ents[k][3]]
        return out
    cur = 0
    for part in want.split("/"):
        cur = next((k for k in kids(cur) if ents[k][0].lower() == part.lower()), None)
        if cur is None:
            return b""
    name, typ, _, _, _, start, size = ents[cur]
    if size < u32(56):
        root = b"".join(sec(s) for s in chain(ents[0][5], fat))
        mfat = []
        for s in chain(u32(60), fat):
            t = sec(s)
            mfat += [int.from_bytes(t[i:i + 4], "little") for i in range(0, ss, 4)]
        data = b"".join(root[m * mss:(m + 1) * mss] for m in chain(start, mfat))
    else:
        data = b"".join(sec(s) for s in chain(start, fat))
    return data[:size]
# QUEUE Q-121 part 2 pourhatch: the hatched pour saved in the form measured in RefEDA (N-051) – its Polygons6 record (the
# second) with HATCHSTYLE=Vertical, GRIDSIZE=20mil, TRACKWIDTH=8mil; its copper = Tracks6 records with polygon index 1
# (at least 8; head flags 0x000C hatch / 0x000E border, both present, no other); no Regions6 record of polygon 1
uphh = json.load(open(os.path.join(sys.argv[6], "ui_script_pourhatch.json")))
_phf = os.path.join(sys.argv[6], "sample_pourhatch", "Demo.PcbDoc")
def _ph_heads(d):
    out, i = [], 0
    while i + 12 <= len(d):
        n = int.from_bytes(d[i + 1:i + 5], "little")
        if int.from_bytes(d[i + 10:i + 12], "little") == 1:
            out.append(int.from_bytes(d[i + 6:i + 8], "little"))
        i += 5 + n
    return out
_php = [r.decode("latin1") + "|" for r in _re.findall(rb"POLYGONTYPE=Polygon[^\x00]*", _cfb_stream(_phf, "Polygons6/Data"))] if os.path.isfile(_phf) else []
_pht = _ph_heads(_cfb_stream(_phf, "Tracks6/Data")) if os.path.isfile(_phf) else []
_phr = _ph_heads(_cfb_stream(_phf, "Regions6/Data")) if os.path.isfile(_phf) else [0]
pourhatch_saved = [len(_php), all(k in (_php[1] if len(_php) > 1 else "") for k in ("|HATCHSTYLE=Vertical|", "|GRIDSIZE=20mil|", "|TRACKWIDTH=8mil|")), len(_pht) >= 8, sorted(set(_pht)) == [0x000C, 0x000E], len(_phr)]
pourhatch_ok = pourhatch_saved == [2, True, True, True, 0]
sheets_ok = sheets_ok and uphh.get("ok") is True and uphh.get("steps_done") == uphh.get("steps_total") and pourhatch_ok
note_sheets("install_test.sh Q-121 pourhatch_ok")
# QUEUE Q-507 fanout: the connection of R1 (a track and a via) is gone, two stubs with a via each are saved
ufo = json.load(open(os.path.join(sys.argv[6], "ui_script_fanout.json")))
_fof = os.path.join(sys.argv[6], "sample_fanout", "Demo.PcbDoc")
fanout_saved = [int.from_bytes(_cfb_stream(_fof, s)[:4], "little") for s in ("Tracks6/Header", "Vias6/Header")] if os.path.isfile(_fof) else []
sheets_ok = sheets_ok and ufo.get("ok") is True and ufo.get("steps_done") == ufo.get("steps_total") and fanout_saved == [2, 2]
note_sheets(f"install_test.sh Q-507 fanout: saved tracks and vias {fanout_saved}")
# Q-374 fillextras: exactly three saved fills (Fills6 bodies: layer u8 0 – 1 top / 32 bottom, net u16 3 – index in Nets6,
# 0xffff none, corners 4 x i32 13..29 in 1e-4 mil, within 0.1 mm): the one over R1 pad 1 took its net GND, the one after L
# is on the bottom layer, the Alt one keeps the second corner at y 850 (the click was at 860); the last two have no net
ufx = json.load(open(os.path.join(sys.argv[6], "ui_script_fillextras.json")))
_fxf = os.path.join(sys.argv[6], "sample_fillextras", "Demo.PcbDoc")
_fx, _fxi, _fxs = [], 0, _cfb_stream(_fxf, "Fills6/Data") if os.path.isfile(_fxf) else b""
while _fxi + 5 + 29 <= len(_fxs):
    _fxb = _fxs[_fxi + 5:]
    _fx.append((_fxb[0], int.from_bytes(_fxb[3:5], "little"), _st.unpack_from("<4i", _fxb, 13)))
    _fxi += 5 + int.from_bytes(_fxs[_fxi + 1:_fxi + 5], "little")
_fx_want = [(1, 0, (540, 570, 595, 630)), (32, 0xFFFF, (800, 800, 1000, 1000)), (1, 0xFFFF, (1100, 800, 1250, 850))]
_fx_nets = [_re.split(rb"[|\x00]", n)[0] for n in _cfb_stream(_fxf, "Nets6/Data").split(b"|NAME=")[1:]] if os.path.isfile(_fxf) else []
fillextras_saved = [len(_fx) == 3, _fx_nets[:1] == [b"GND"]] + [sum(l == wl and n == wn and all(abs(a - b * 10000) <= 39370 for a, b in zip(q, w)) for l, n, q in _fx) == 1 for wl, wn, w in _fx_want]
fillextras_ok = fillextras_saved == [True] * 5
sheets_ok = sheets_ok and ufx.get("ok") is True and ufx.get("steps_done") == ufx.get("steps_total") and fillextras_ok
note_sheets(f"install_test.sh Q-374 fillextras_ok {fillextras_saved} {_fx}")
# QUEUE Q-490 stitch: the via of the sample board and the 8 stitching vias are saved
ust = json.load(open(os.path.join(sys.argv[6], "ui_script_stitch.json")))
_stf = os.path.join(sys.argv[6], "sample_stitch", "Demo.PcbDoc")
stitch_saved = int.from_bytes(_cfb_stream(_stf, "Vias6/Header")[:4], "little") if os.path.isfile(_stf) else 0
stitch_ok = ust.get("ok") is True and ust.get("steps_done") == ust.get("steps_total") and stitch_saved == 9
print("Q-490 stitch", ust.get("ok"), f'{ust.get("steps_done")}/{ust.get("steps_total")}', "saved vias", stitch_saved, file=sys.stderr)
sheets_ok = sheets_ok and stitch_ok
note_sheets("stitch: the ui-script or the number of saved vias")
_q41d = _cfb_stream(os.path.join(sys.argv[6], "sample_drcdialog", "Demo.PcbDoc"), "Design Rule Checker Options6/Data")
_q41p = os.path.join(sys.argv[6], "sample_drcdialog", "Project Outputs for Demo", "Design Rule Check - Demo.html")
_q41h = open(_q41p, encoding="utf-8").read() if os.path.exists(_q41p) else ""
drcdialog_saved = [b"ONLINERULESETTOCHECK=0,1,3,4,5," in _q41d, b"|RULESETTOCHECK=0,1,2,3,4,5," in _q41d] + [n in _q41h for n in ("Clearance", "Width_GND", "RoutingVias", "HoleSize", "ShortCircuit", "UnRoutedNet")]
uq41j = json.load(open(os.path.join(sys.argv[6], "ui_script_drcjump.json")))
uq41e = json.load(open(os.path.join(sys.argv[6], "ui_script_ercjump.json")))
uq41o = json.load(open(os.path.join(sys.argv[6], "ui_script_drconline.json")))
# drcbatch: the report page of the violations board names every rule of the checked types, the two report options
# and says how the starved thermals were counted
uq41b = json.load(open(os.path.join(sys.argv[6], "ui_script_drcbatch.json")))
_q41bp = os.path.join(sys.argv[6], "sample_drcbatch", "Violations", "Project Outputs for Violations", "Design Rule Check - Violations.html")
_q41bh = open(_q41bp, encoding="utf-8").read() if os.path.exists(_q41bp) else ""
drcbatch_report = [n in _q41bh for n in ("Clearance", "Width", "RoutingLayers", "RoutingVias", "ShortCircuit", "UnRoutedNet", "MinimumAnnularRing", "HoleSize", "UnConnectedPin", "Height", "HoleToHoleClearance", "UnpouredPolygon", "BoardOutlineClearance", "Starved thermal: 1 of 4 spokes", "Polygon neck: copper 0.102 mm", "starved thermals on (below 50 % of the spokes")]
q041_ok = rulesedit_saved == [True] * 4 and drcdialog_saved == [True] * 8 and drcbatch_report == [True] * 16 and all(u.get("ok") is True and u.get("steps_done") == u.get("steps_total") for u in (uq41r, uq41d, uq41j, uq41e, uq41o, uq41b))
sheets_ok = sheets_ok and q041_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and q041_ok")
print("Q-041 rulesedit", rulesedit_saved, "drcdialog", drcdialog_saved, "drcjump", uq41j.get("ok"), "ercjump", uq41e.get("ok"), "drconline", uq41o.get("ok"), "drcbatch", uq41b.get("ok"), drcbatch_report, file=sys.stderr)
# QUEUE Q-099 (M1 step 12, after the stream reader above: PCB1.PcbDoc of M1 is large enough for a record to cross a
# sector boundary): ONE polygon pour, on the bottom layer, named after GND by Auto Naming, on a net, with the corners
# of the script and with its copper (one fill region in both region streams)
_m1pd = os.path.join(_m1d, "PCB1.PcbDoc")
_m1pp = _cfb_stream(_m1pd, "Polygons6/Data").decode("latin1") if os.path.isfile(_m1pd) else ""
m1_pour = [_m1pp.count("POLYGONTYPE=Polygon") == 1, "|LAYER=BOTTOM|" in _m1pp, "|NAME=GND_L02_P000|" in _m1pp, "|AUTONAME=TRUE" in _m1pp, _re.search(r"\|NET=\d+\|", _m1pp) is not None,
           "|VX0=1771.6535mil|VY0=1771.6535mil|" in _m1pp and "|VX2=3346.4567mil|VY2=2952.7559mil|" in _m1pp, "|HATCHSTYLE=Solid|" in _m1pp,
           [_cfb_stream(_m1pd, st).count(b"SUBPOLYINDEX=0") for st in ("Regions6/Data", "ShapeBasedRegions6/Data")] == [1, 1] if os.path.isfile(_m1pd) else False]
sheets_ok = sheets_ok and m1_pour == [True] * 8
note_sheets("install_test.sh Q-099 m1_pour")
print("Q-099 m1 step 12 pour", m1_pour, file=sys.stderr)
# QUEUE Q-114 (M1 steps 9 + 13, through the stream reader): the board of Add New has six rules – Clearance 0.2 mm and Width
# 0.2 / 0.25 / 1 mm as step 9 typed them; the Design Rule Checker options are saved with Batch Un-Routed Net (16)
# ticked (Q-096: step 11 routes every net) and the Online list of a new board (measured, Q-276); the 20 parts stand inside the 50 x 40 mm
# shape (reference points); Q-096 (M1 step 11): Tracks6 = the 20 silk lines of the footprints + the routed copper (22
# routes of at least two tracks + the bottom track; the track made on purpose is gone), Vias6 = the one GND via
_m1rl = _cfb_stream(_m1pd, "Rules6/Data").decode("latin1") if os.path.isfile(_m1pd) else ""
_m1do = _cfb_stream(_m1pd, "Design Rule Checker Options6/Data").decode("latin1") if os.path.isfile(_m1pd) else ""
_m1bl = (_re.search(r"\|RULESETTOCHECK=([0-9,]*)\|", _m1do) or _re.search("()", "")).group(1).split(",")
_m1cx = [(float(x), float(y)) for x, y in _re.findall(r"\|X=([0-9.]+)mil\|Y=([0-9.]+)mil\|", _cfb_stream(_m1pd, "Components6/Data").decode("latin1"))] if os.path.isfile(_m1pd) else []
m1_rules = [_m1rl.count("|RULEKIND=") == 6 and _cfb_stream(_m1pd, "Rules6/Header") == (6).to_bytes(4, "little") if os.path.isfile(_m1pd) else False,
            "|RULEKIND=Clearance|" in _m1rl and "|GAP=7.874mil|GENERICCLEARANCE=7.874mil|" in _m1rl,
            "|RULEKIND=Width|" in _m1rl and "|MAXLIMIT=39.3701mil|MINLIMIT=7.874mil|PREFEREDWIDTH=9.8425mil" in _m1rl,
            "16" in _m1bl and "15" in _m1bl and "18" in _m1bl and "2" in _m1bl,
            "|ONLINERULESETTOCHECK=0,1,2,3,4,5,9,11,15,17,18,22,23,24,45,46,47,50,51,55,60,62,67,68|" in _m1do,
            len(_m1cx) == 20 and all(1574.8 < x < 3543.3 and 1574.8 < y < 3149.6 for x, y in _m1cx),
            65 <= int.from_bytes(_cfb_stream(_m1pd, "Tracks6/Header")[:4], "little") <= 200 and _cfb_stream(_m1pd, "Vias6/Header") == (1).to_bytes(4, "little") if os.path.isfile(_m1pd) else False]
sheets_ok = sheets_ok and m1_rules == [True] * 7
note_sheets("install_test.sh Q-114 m1_rules")
print("Q-114 m1 steps 9 + 13 rules / checker options / parts on the board", m1_rules, file=sys.stderr)
# QUEUE Q-096 phase 7 (M1 step 14): the outputs of the routed M1 board in "Project Outputs for M1" – Gerber: the top
# copper names the net VCC (routed on top only), the bottom copper the net GND (pour + the track behind the via), the
# plated drill file has the via (0.7112 mm tool) and the free pads; the pick and place file lists R1 … R20 (header + 20
# lines); the BOM one line of 20 x R0603; the Smart PDF at least two pages (sheet + board)
_m1o = os.path.join(_m1d, "Project Outputs for M1")
_m1o_rd = lambda *a: open(os.path.join(_m1o, *a), "rb").read().decode("utf-8", "replace") if os.path.isfile(os.path.join(_m1o, *a)) else ""
_m1o_pp = [l.split(",")[0] for l in _m1o_rd("Pick Place", "Pick Place for PCB1.csv").splitlines()]
_m1o_drl = _m1o_rd("Gerber", "drill_pth.drl")
_m1o_pdf = open(os.path.join(_m1o, "PDF", "M1.pdf"), "rb").read() if os.path.isfile(os.path.join(_m1o, "PDF", "M1.pdf")) else b""
m1_outputs = ["%TF.FileFunction,Copper,L1,Top" in _m1o_rd("Gerber", "copper_l1.gbr") and "%TO.N,VCC*%" in _m1o_rd("Gerber", "copper_l1.gbr"),
              "%TF.FileFunction,Copper,L2,Bot" in _m1o_rd("Gerber", "copper_l2.gbr") and "%TO.N,GND*%" in _m1o_rd("Gerber", "copper_l2.gbr") and "%TO.N,VCC*%" not in _m1o_rd("Gerber", "copper_l2.gbr"),
              "T1C0.711200" in _m1o_drl and "X51.000000Y51.000000" in _m1o_drl and "X63.500000Y51.000000" in _m1o_drl and len(_re.findall(r"(?m)^X[0-9.]+Y[0-9.]+$", _m1o_drl)) == 3,
              _m1o_pp[:1] == ["Designator"] and sorted(_m1o_pp[1:]) == sorted(f"R{i}" for i in range(1, 21)),
              # the BOM of the Reports menu is for a spreadsheet: it starts with the UTF-8 mark, the pick and place file does not
              _m1o_rd("BOM", "PCB1 BOM.csv").startswith("\ufeff") and any(l.startswith("1,20,") and ",R0603," in l and "R1, R2, " in l and "R20" in l for l in _m1o_rd("BOM", "PCB1 BOM.csv").splitlines()),
              _m1o_pdf[:5] == b"%PDF-" and len(_re.findall(rb"/Type\s*/Page\b", _m1o_pdf)) >= 2]
sheets_ok = sheets_ok and m1_outputs == [True] * 6
note_sheets("install_test.sh Q-096 m1_outputs")
print("Q-096 m1 steps 11 + 14 routed board / outputs", m1_outputs, file=sys.stderr)
# QUEUE Q-074: drccopper – Report Dead Copper ticked in the window: the report page lists the island of GND_BOTTOM
# and says which area was used
uq74 = json.load(open(os.path.join(sys.argv[6], "ui_script_drccopper.json")))
_q74p = os.path.join(sys.argv[6], "sample_drccopper", "Project Outputs for Demo", "Design Rule Check - Demo.html")
_q74h = open(_q74p, encoding="utf-8").read() if os.path.exists(_q74p) else ""
drccopper_report = [n in _q74h for n in ("Dead copper: an island of Polygon GND_BOTTOM", "broken planes on", "dead copper on (islands from 100 sq mil")]
q074_ok = drccopper_report == [True] * 3 and uq74.get("ok") is True and uq74.get("steps_done") == uq74.get("steps_total")
sheets_ok = sheets_ok and q074_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and q074_ok")
print("Q-074 drccopper", uq74.get("ok"), uq74.get("steps_done"), "/", uq74.get("steps_total"), drccopper_report, file=sys.stderr)
# QUEUE Q-052: drcmore – the nine checks of Q-052 on MoreViolations.PcbDoc (online rows follow a dragged part, the
# batch check lists one violation per type, each row selects its culprits); the report page names the nine rules
uq52 = json.load(open(os.path.join(sys.argv[6], "ui_script_drcmore.json")))
_q52p = os.path.join(sys.argv[6], "sample_drcmore", "MoreViolations", "Project Outputs for MoreViolations", "Design Rule Check - MoreViolations.html")
_q52h = open(_q52p, encoding="utf-8").read() if os.path.exists(_q52p) else ""
drcmore_report = [n in _q52h for n in ("SMDToCorner", "ComponentClearance", "SMDToPlane", "DiffPairsRouting", "MinimumSolderMaskSliver", "SilkToSolderMaskClearance", "SilkToSilkClearance", "NetAntennae", "SMDEntry", "stub 3.810 mm", "through a long side of the pad")]
q052_ok = drcmore_report == [True] * 11 and uq52.get("ok") is True and uq52.get("steps_done") == uq52.get("steps_total")
sheets_ok = sheets_ok and q052_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and q052_ok")
print("Q-052 drcmore", uq52.get("ok"), uq52.get("steps_done"), "/", uq52.get("steps_total"), drcmore_report, file=sys.stderr)
# QUEUE Q-518 deletepad: 6 of the 7 pads are saved, each with its GUID (the via has one, too) and its unique id
udp = json.load(open(os.path.join(sys.argv[6], "ui_script_deletepad.json")))
_dpf = os.path.join(sys.argv[6], "sample_deletepad", "PadLists", "PadLists.PcbDoc")
deletepad_saved = [int.from_bytes(_cfb_stream(_dpf, f"{s}/Header")[:4], "little") for s in ("Pads6", "PrimitiveGuids", "UniqueIDPrimitiveInformation")] if os.path.isfile(_dpf) else []
deletepad_ok = udp.get("ok") is True and udp.get("steps_done") == udp.get("steps_total") and deletepad_saved == [6, 7, 6]
print("Q-518 deletepad", udp.get("ok"), f'{udp.get("steps_done")}/{udp.get("steps_total")}', "saved pads, guids, ids", deletepad_saved, file=sys.stderr)
sheets_ok = sheets_ok and deletepad_ok
note_sheets("deletepad: the ui-script or the number of saved pads and entries")
# deletepart: R1 goes with its two pads, 1 of 2 components and 5 of 7 pads are saved
udt = json.load(open(os.path.join(sys.argv[6], "ui_script_deletepart.json")))
_dtf = os.path.join(sys.argv[6], "sample_deletepart", "PadLists", "PadLists.PcbDoc")
deletepart_saved = [int.from_bytes(_cfb_stream(_dtf, f"{s}/Header")[:4], "little") for s in ("Components6", "Pads6", "PrimitiveGuids", "UniqueIDPrimitiveInformation")] if os.path.isfile(_dtf) else []
deletepart_ok = udt.get("ok") is True and udt.get("steps_done") == udt.get("steps_total") and deletepart_saved == [1, 5, 6, 5]
print("deletepart", udt.get("ok"), f'{udt.get("steps_done")}/{udt.get("steps_total")}', "saved components, pads, guids, ids", deletepart_saved, file=sys.stderr)
sheets_ok = sheets_ok and deletepart_ok
note_sheets("deletepart: the ui-script or the number of saved components, pads and entries")
# QUEUE Q-431: angleneck – Acute Angle and SMD Neck-Down rules made, checked by the batch check and saved
uq431 = json.load(open(os.path.join(sys.argv[6], "ui_script_angleneck.json")))
_q431 = _cfb_stream(os.path.join(sys.argv[6], "sample_angleneck", "Demo.PcbDoc"), "Rules6/Data").decode("latin1")
q431_saved = [_q431.count("RULEKIND=AcuteAngle|") == 1, "|MINIMUM= 6.00000000000000E+0001|" in _q431, _q431.count("RULEKIND=SMDNeckDown|") == 1, "|PERCENT=5.000" in _q431]
q431_ok = q431_saved == [True] * 4 and uq431.get("ok") is True and uq431.get("steps_done") == uq431.get("steps_total")
sheets_ok = sheets_ok and q431_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and q431_ok")
print("Q-431 angleneck", uq431.get("ok"), uq431.get("steps_done"), "/", uq431.get("steps_total"), q431_saved, file=sys.stderr)
# QUEUE Q-137: every text of the board saved by placestring stands at its position in RefEDA too – geometry bytes 232..240
# say "no second place" (zeros there open the text at 0, 0) and 244..252 repeat the position at 13..21
_q137, _q137g = _cfb_stream(os.path.join(sys.argv[6], "sample_placestring", "Demo.PcbDoc"), "Texts6/Data"), []
_q137i = 0
while _q137i + 5 <= len(_q137):
    _q137e = _q137i + 5 + _st.unpack_from("<I", _q137, _q137i + 1)[0]
    _q137g.append(_q137[_q137i + 5:_q137e])
    _q137i = _q137e + 4 + _st.unpack_from("<I", _q137, _q137e)[0]
q137_places = sum(g[232:240] == bytes([0, 0, 0, 128] * 2) and g[244:252] == g[13:21] for g in _q137g)
q137_ok = len(_q137g) >= 4 and q137_places == len(_q137g)
sheets_ok = sheets_ok and q137_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and q137_ok")
print("Q-137 text places", q137_places, "/", len(_q137g), file=sys.stderr)
# QUEUE Q-135: q135cc – Component Clearance Vertical Clearance Mode Infinite + the two key-only boxes, saved board
uq135 = json.load(open(os.path.join(sys.argv[6], "ui_script_q135cc.json")))
_q135p = os.path.join(sys.argv[6], "sample_q135cc", "MoreViolations", "MoreViolations.PcbDoc")
_q135 = open(_q135p, "rb").read() if os.path.exists(_q135p) else b""
q135_saved = [b"|VERTICALGAP=100000mil|" in _q135, b"DONOTCHECKWITHOUT3DBODY=TRUE" in _q135, b"CHECKCOMPONENTBOUNDARY=TRUE" in _q135, b"|COLLISIONCHECKMODE=1|" in _q135]
q135_ok = q135_saved == [True] * 4 and uq135.get("ok") is True and uq135.get("steps_done") == uq135.get("steps_total")
sheets_ok = sheets_ok and q135_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and q135_ok")
print("Q-135 q135cc", uq135.get("ok"), uq135.get("steps_done"), "/", uq135.get("steps_total"), q135_saved, file=sys.stderr)
# QUEUE Q-053: pourcutout – a polygon pour cutout and a board cutout placed, moved, reshaped, re-kinded and deleted in
# the installed app; the saved board holds ONE region record of kind 1 (TOP) and ONE board cutout (MULTILAYER, KIND=0 with ISBOARDCUTOUT), in both
# region streams (read as streams: a record may cross a sector boundary)
uq53 = json.load(open(os.path.join(sys.argv[6], "ui_script_pourcutout.json")))
_q53d = os.path.join(sys.argv[6], "sample_pourcutout", "Demo.PcbDoc")
_q53r, _q53s = _cfb_stream(_q53d, "Regions6/Data"), _cfb_stream(_q53d, "ShapeBasedRegions6/Data")
pourcutout_saved = [_q53r.count(b"|KIND=1|"), _q53r.count(b"|ISBOARDCUTOUT=TRUE"), _q53r.count(b"V7_LAYER=MULTILAYER|"), _q53s.count(b"|KIND=1|"), _q53s.count(b"|ISBOARDCUTOUT=TRUE"), _q53s.count(b"V7_LAYER=MULTILAYER|")]
q053_cutout_ok = pourcutout_saved == [1] * 6 and uq53.get("ok") is True and uq53.get("steps_done") == uq53.get("steps_total")
sheets_ok = sheets_ok and q053_cutout_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and q053_cutout_ok")
print("Q-053 pourcutout", uq53.get("ok"), uq53.get("steps_done"), "/", uq53.get("steps_total"), pourcutout_saved, file=sys.stderr)
# QUEUE Q-053: convertshape – Tools › Convert › Create … from Selected Primitives and Define Board Shape from Selected
# Objects; the saved board holds a free copper region, a polygon pour cutout and two board cutouts (KIND=0 like the copper; closed outline +
# outer edges of the open L) in both region streams, and the board record is the 3–37 mm × 3–27 mm rectangle
uq53c = json.load(open(os.path.join(sys.argv[6], "ui_script_convertshape.json")))
_q53cd = os.path.join(sys.argv[6], "sample_convertshape", "Demo.PcbDoc")
_q53cb = _cfb_stream(_q53cd, "Board6/Data").decode("latin1")
convertshape_saved = [_cfb_stream(_q53cd, st).count(n) for st in ("Regions6/Data", "ShapeBasedRegions6/Data") for n in (b"|KIND=0|SUBPOLYINDEX=-1|", b"|KIND=1|", b"|ISBOARDCUTOUT=TRUE", b"V7_LAYER=MULTILAYER|")]
convertshape_board = [n in _q53cb for n in ("|VX0=118.1102mil|VY0=118.1102mil|", "|VX2=1456.6929mil|VY2=1062.9921mil|", "|VX4=118.1102mil|VY4=118.1102mil")] + ["|VX5=" not in _q53cb]
q053_convert_ok = convertshape_saved == [3, 1, 2, 2] * 2 and convertshape_board == [True] * 4 and uq53c.get("ok") is True and uq53c.get("steps_done") == uq53c.get("steps_total")
sheets_ok = sheets_ok and q053_convert_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and q053_convert_ok")
print("Q-053 convertshape", uq53c.get("ok"), uq53c.get("steps_done"), "/", uq53c.get("steps_total"), convertshape_saved, convertshape_board, file=sys.stderr)
# QUEUE Q-053: polyops – slice, combine, subtract, explode; the saved board holds four polygon records (bottom pour, the
# upper slice piece 6.2–17.8 × 12.127–17.8 mm, the big pour and the small one inside it), one polygon pour cutout
# (subtract) and one free copper region (the exploded combined pour) in both region streams
uq53p = json.load(open(os.path.join(sys.argv[6], "ui_script_polyops.json")))
_q53pd = os.path.join(sys.argv[6], "sample_polyops", "Demo.PcbDoc")
_q53pg = _cfb_stream(_q53pd, "Polygons6/Data").decode("latin1")
polyops_saved = [_q53pg.count("POLYGONTYPE=Polygon"), "|VX0=244.0945mil|VY0=477.4409mil|" in _q53pg, "|VX2=700.7874mil|VY2=700.7874mil|" in _q53pg, "|VX1=1417.3228mil|VY1=472.4409mil|" in _q53pg] + [_cfb_stream(_q53pd, st).count(n) for st in ("Regions6/Data", "ShapeBasedRegions6/Data") for n in (b"|KIND=0|SUBPOLYINDEX=-1|", b"|KIND=1|")]
q053_polyops_ok = polyops_saved == [4, True, True, True, 1, 1, 1, 1] and uq53p.get("ok") is True and uq53p.get("steps_done") == uq53p.get("steps_total")
sheets_ok = sheets_ok and q053_polyops_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and q053_polyops_ok")
print("Q-053 polyops", uq53p.get("ok"), uq53p.get("steps_done"), "/", uq53p.get("steps_total"), polyops_saved, file=sys.stderr)
# QUEUE Q-520: regionarc – an arc on a copper region with a hole: both region streams of the saved board hold the region
# on TOP with one hole (the u16 eight bytes before the text); its outline has more than 20 corners in Regions6 and one arc
# (first byte of a 37-byte corner) in ShapeBasedRegions6
ura520 = json.load(open(os.path.join(sys.argv[6], "ui_script_regionarc.json")))
_ra520d = os.path.join(sys.argv[6], "sample_regionarc", "Demo.PcbDoc")
regionarc_saved = []
for _ra520s in ("Regions6/Data", "ShapeBasedRegions6/Data"):
    _ra520 = _cfb_stream(_ra520d, _ra520s)
    _ra520i = _ra520.find(b"V7_LAYER=TOP|")
    while _ra520i >= 0:
        _ra520e = _ra520.find(b"\0", _ra520i)
        if _ra520[_ra520i - 8] == 1:
            _ra520n = int.from_bytes(_ra520[_ra520e + 1:_ra520e + 5], "little")
            _ra520a = sum(_ra520[_ra520e + 5 + 37 * k] == 1 for k in range(_ra520n)) if "Shape" in _ra520s else None
            regionarc_saved.append(b"|ISSHAPEBASED=TRUE" in _ra520[_ra520i:_ra520e] and (_ra520n > 20 if _ra520a is None else _ra520a == 1))
        _ra520i = _ra520.find(b"V7_LAYER=TOP|", _ra520e)
regionarc_ok = regionarc_saved == [True, True] and ura520.get("ok") is True and ura520.get("steps_done") == ura520.get("steps_total")
sheets_ok = sheets_ok and regionarc_ok
note_sheets("install_test.sh Q-520 regionarc_ok")
print("Q-520 regionarc", regionarc_saved, ura520.get("steps_done"), "/", ura520.get("steps_total"), file=sys.stderr)
# QUEUE Q-053: moveshape – Move Board Shape (turned 90°, mirrored, put down at (2, 2) mm); the saved board record is
# the 30 × 40 mm outline from (2, 2) mm and the board cutout region is there once in both region streams
uq53m = json.load(open(os.path.join(sys.argv[6], "ui_script_moveshape.json")))
_q53md = os.path.join(sys.argv[6], "sample_moveshape", "Demo.PcbDoc")
_q53mb = _cfb_stream(_q53md, "Board6/Data").decode("latin1")
moveshape_saved = [bool(_re.search(n, _q53mb)) for n in (r"\|VX0=78\.7402mil\|VY0=78\.7402mil\|", r"\|VX1=78\.7402mil\|VY1=1653\.543\dmil\|", r"\|VX2=1259\.842\dmil\|VY2=1653\.543\dmil\|", r"\|VX3=1259\.842\dmil\|VY3=78\.7402mil\|")] + ["|VX5=" not in _q53mb] + [_cfb_stream(_q53md, st).count(b"|ISBOARDCUTOUT=TRUE") for st in ("Regions6/Data", "ShapeBasedRegions6/Data")]
q053_moveshape_ok = moveshape_saved == [True] * 5 + [1, 1] and uq53m.get("ok") is True and uq53m.get("steps_done") == uq53m.get("steps_total")
sheets_ok = sheets_ok and q053_moveshape_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and q053_moveshape_ok")
print("Q-053 moveshape", uq53m.get("ok"), uq53m.get("steps_done"), "/", uq53m.get("steps_total"), moveshape_saved, file=sys.stderr)
# QUEUE Q-109: q109board – P, Y; Modify Board Shape (notch 10–20 × 25–30 mm); Create Primitives from Board Shape with
# Route Tool Outline; Move Board to (5, 5) mm; the saved board record has 8 corners (+ the closing one), the lower-left
# one at (5, 5) mm and the notch corner (15, 30) mm after the move
uq109 = json.load(open(os.path.join(sys.argv[6], "ui_script_q109board.json")))
_q109b = _cfb_stream(os.path.join(sys.argv[6], "sample_q109board", "Demo.PcbDoc"), "Board6/Data").decode("latin1")
q109_saved = [bool(_re.search(n, _q109b)) for n in (r"\|VX5=196\.8504mil\|VY5=196\.8504mil\|", r"\|VX2=590\.5512mil\|VY2=1181\.1024mil\|", r"\|VX8=")] + ["|VX9=" not in _q109b]
q109_ok = q109_saved == [True] * 4 and uq109.get("ok") is True and uq109.get("steps_done") == uq109.get("steps_total")
sheets_ok = sheets_ok and q109_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and q109_ok")
print("Q-109 q109board", uq109.get("ok"), uq109.get("steps_done"), "/", uq109.get("steps_total"), q109_saved, file=sys.stderr)
# QUEUE Q-110: q110guides – the saved board record holds the polar grid and ONE guide: the vertical one moved to
# x = 25 mm (984.252mil); the point guide was deleted
uq110 = json.load(open(os.path.join(sys.argv[6], "ui_script_q110guides.json")))
_q110b = _cfb_stream(os.path.join(sys.argv[6], "sample_q110guides", "Demo.PcbDoc"), "Board6/Data").decode("latin1")
q110_saved = ["|GR0_TYPE=PolarGrid|" in _q110b, "|GU0_TYPE=Line|" in _q110b, "|GU0_X1=984.252mil|GU0_Y1=-99999mil|GU0_X2=984.252mil|GU0_Y2=99999mil|" in _q110b, "|GU1_" not in _q110b]
q110_ok = q110_saved == [True] * 4 and uq110.get("ok") is True and uq110.get("steps_done") == uq110.get("steps_total")
sheets_ok = sheets_ok and q110_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and q110_ok")
print("Q-110 q110guides", uq110.get("ok"), uq110.get("steps_done"), "/", uq110.get("steps_total"), q110_saved, file=sys.stderr)
# QUEUE Q-128: q128guides – the saved board record holds guide 1 turned to +45 degrees at X = 15 mm (590.5512mil),
# the point guide moved to (5, 27) mm (196.8504mil, 1062.9921mil), no third guide; grid A (Lines) back on top
uq128 = json.load(open(os.path.join(sys.argv[6], "ui_script_q128guides.json")))
_q128b = _cfb_stream(os.path.join(sys.argv[6], "sample_q128guides", "Demo.PcbDoc"), "Board6/Data").decode("latin1")
q128_saved = [x in _q128b for x in ("|GU0_TYPE=Line|", "|GU0_X1=-99408.4488mil|GU0_Y1=-", "|GU0_X2=100589.5512mil|", "|GU0_OX=590.5512mil|", "|GU1_TYPE=Point|GU1_COLOR=", "|GU1_X=196.8504mil|GU1_Y=1062.9921mil|", "|GR0_DRAWMODE=0|", "|GR0_PRIO=1|", "|GR1_PRIO=2|")] + ["|GU2_" not in _q128b]
q128_ok = q128_saved == [True] * 10 and uq128.get("ok") is True and uq128.get("steps_done") == uq128.get("steps_total")
sheets_ok = sheets_ok and q128_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and q128_ok")
print("Q-128 q128guides", uq128.get("ok"), uq128.get("steps_done"), "/", uq128.get("steps_total"), q128_saved, file=sys.stderr)
# QUEUE Q-112: q112links – the link handed over to the running app (exit 0 of the second start, the jump in Messages);
# the saved Rules6: a Clearance rule from the built-in template (GAP=10mil), the sample's own (UNIQUEID SAMPLECL) gone,
# a PolygonConnect rule from the factory template (Q-130);
# the desktop entry registers x-scheme-handler/tracetium with %U
uq112 = json.load(open(os.path.join(sys.argv[6], "ui_script_q112links.json")))
_q112r = _cfb_stream(os.path.join(sys.argv[6], "sample_q112links", "Demo.PcbDoc"), "Rules6/Data").decode("latin1")
_q112d = open(os.path.join(sys.argv[6], "deeplink_desktop.txt")).read().strip()
q112_saved = ["RULEKIND=Clearance" in _q112r, "GAP=10mil" in _q112r, "SAMPLECL" not in _q112r, _q112d == "yes"]
# Q-130: New Rule of Polygon Connect Style from the measured factory template (N-046 DEF_20)
q112_saved.append(all(x in _q112r for x in ("RULEKIND=PolygonConnect", "CONNECTSTYLE=Relief", "AIRGAPWIDTH=10mil", "POLYGONRELIEFANGLE=90 Angle")))
q112_ok = q112_saved == [True] * 5 and uq112.get("ok") is True and uq112.get("steps_done") == uq112.get("steps_total")
sheets_ok = sheets_ok and q112_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and q112_ok")
print("Q-112 q112links", uq112.get("ok"), uq112.get("steps_done"), "/", uq112.get("steps_total"), q112_saved, file=sys.stderr)
# QUEUE Q-113: q113dims – the saved Dimensions.PcbDoc: ONE dimension record left (the other exploded), its second
# reference attached to a pad; the exploded value string 12.70mm in Texts6
uq113 = json.load(open(os.path.join(sys.argv[6], "ui_script_q113dims.json")))
_q113f = os.path.join(sys.argv[6], "sample_q113dims", "Dimensions", "Dimensions.PcbDoc")
_q113d = _cfb_stream(_q113f, "Dimensions6/Data").decode("latin1")
_q113t = _cfb_stream(_q113f, "Texts6/Data")
q113_saved = [_q113d.count("DIMENSIONKIND=") == 1, "REFERENCE1OBJECTSTRING=Pad" in _q113d, b"12.70mm" in _q113t]
q113_ok = q113_saved == [True] * 3 and uq113.get("ok") is True and uq113.get("steps_done") == uq113.get("steps_total")
sheets_ok = sheets_ok and q113_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and q113_ok")
print("Q-113 q113dims", uq113.get("ok"), uq113.get("steps_done"), "/", uq113.get("steps_total"), q113_saved, file=sys.stderr)
# Q-137: q137kinds – the saved DimensionKinds.PcbDoc: seven dimension records left (the leader exploded, the
# radius free without its arc), arc 2 now named as arc 1, the diameter on the top of its smaller arc (500 + 170 mil), the leader's words in Texts6
uq137 = json.load(open(os.path.join(sys.argv[6], "ui_script_q137kinds.json")))
_q137f = os.path.join(sys.argv[6], "sample_q137kinds", "DimensionKinds", "DimensionKinds.PcbDoc")
_q137d = _cfb_stream(_q137f, "Dimensions6/Data").decode("latin1")
_q137t = _cfb_stream(_q137f, "Texts6/Data")
q137_saved = [_q137d.count("DIMENSIONKIND=") == 7, "DIMENSIONKIND=4|" not in _q137d, "|REFERENCE0OBJECTSTRING=NoObject|" in _q137d.split("DIMENSIONKIND=3|")[-1].split("\0")[0], "REFERENCE0PRIM=1|REFERENCE0OBJECTID=1|" in _q137d and "REFERENCE0PRIM=2|REFERENCE0OBJECTID=1|" not in _q137d, "REFERENCE0POINTY=670mil" in _q137d, b"Fiducial" in _q137t]
q137_ok = q137_saved == [True] * 6 and uq137.get("ok") is True and uq137.get("steps_done") == uq137.get("steps_total")
sheets_ok = sheets_ok and q137_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and q137_ok")
print("Q-137 q137kinds", uq137.get("ok"), uq137.get("steps_done"), "/", uq137.get("steps_total"), q137_saved, file=sys.stderr)
# QUEUE Q-131: q131dims – the saved Dimensions.PcbDoc: ONE dimension record (the other exploded) with its text moved
# by hand (TEXTPOSITION=Manual), both references free (NoObject) and turned to 31.228 degrees; the exploded string
# 12.70mm written in the dimension's TrueType font (Consolas, UTF-16 in Texts6)
uq131 = json.load(open(os.path.join(sys.argv[6], "ui_script_q131dims.json")))
_q131f = os.path.join(sys.argv[6], "sample_q131dims", "Dimensions", "Dimensions.PcbDoc")
_q131d = _cfb_stream(_q131f, "Dimensions6/Data").decode("latin1")
_q131t = _cfb_stream(_q131f, "Texts6/Data")
q131_saved = [_q131d.count("DIMENSIONKIND=") == 1, "|TEXTPOSITION=Manual|" in _q131d, "|REFERENCE0OBJECTSTRING=NoObject|" in _q131d, "|REFERENCE1OBJECTSTRING=NoObject|" in _q131d, "|ANGLE= 3.12280000000000E+0001" in _q131d, b"12.70mm" in _q131t, "Consolas".encode("utf-16-le") in _q131t]
q131_ok = q131_saved == [True] * 7 and uq131.get("ok") is True and uq131.get("steps_done") == uq131.get("steps_total")
sheets_ok = sheets_ok and q131_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and q131_ok")
print("Q-131 q131dims", uq131.get("ok"), uq131.get("steps_done"), "/", uq131.get("steps_total"), q131_saved, file=sys.stderr)
# QUEUE Q-176 (N-072): q176ttgrid – dimension 0 of Dimensions.PcbDoc moved to Top Overlay with an installed TrueType
# face, Gerber written: every region vertex of silk_top.gbr (the glyphs of its 2 mm text; the dimension lines are
# draws) lies on the reference grid – a whole multiple of the unit round(787402 / 1200) = 656 coords = 1666.24 nm from
# the first vertex, within the 1 nm rounding of the file (%FSLAX46Y46*% mm = whole nm)
uq176 = json.load(open(os.path.join(sys.argv[6], "ui_script_q176ttgrid.json")))
_q176p = os.path.join(sys.argv[6], "sample_q176ttgrid", "Dimensions", "Project Outputs for Dimensions", "Gerber", "silk_top.gbr")
_q176g = open(_q176p).read() if os.path.exists(_q176p) else ""
_q176v, _q176in, _q176x, _q176y = [], False, 0, 0
for _q176s in _q176g.replace("\n", "").split("*"):
    if _q176s == "G36":
        _q176in = True
    elif _q176s == "G37":
        _q176in = False
    else:
        _q176m = _re.match(r"^(?:G0?1)?(?:X(-?\d+))?(?:Y(-?\d+))?D0?[12]$", _q176s)
        if _q176m and (_q176m.group(1) or _q176m.group(2)):
            _q176x = int(_q176m.group(1)) if _q176m.group(1) else _q176x
            _q176y = int(_q176m.group(2)) if _q176m.group(2) else _q176y
            if _q176in:
                _q176v.append((_q176x, _q176y))
_q176u = 656 * 2.54
_q176off = [abs(d - round(d / _q176u) * _q176u) for x, y in _q176v for d in (x - _q176v[0][0], y - _q176v[0][1])] if _q176v else []
q176_saved = [len(_q176v) >= 40, max(_q176off, default=99.0) <= 1.5]
q176_ok = q176_saved == [True] * 2 and uq176.get("ok") is True and uq176.get("steps_done") == uq176.get("steps_total")
sheets_ok = sheets_ok and q176_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and q176_ok")
print("Q-176 q176ttgrid", uq176.get("ok"), uq176.get("steps_done"), "/", uq176.get("steps_total"), q176_saved, len(_q176v), round(max(_q176off, default=99.0), 3), file=sys.stderr)
# QUEUE Q-045: connection lines (connlines), their live move with a dragged part (connmove), Ctrl+click net highlight
# (nethighlight) – the scripts check drawn / hidden line counts and the highlight through the app's own paint report
uq45l = json.load(open(os.path.join(sys.argv[6], "ui_script_connlines.json")))
uq45m = json.load(open(os.path.join(sys.argv[6], "ui_script_connmove.json")))
uq45h = json.load(open(os.path.join(sys.argv[6], "ui_script_nethighlight.json")))
q045_ok = all(u.get("ok") is True and u.get("steps_done") == u.get("steps_total") for u in (uq45l, uq45m, uq45h))
sheets_ok = sheets_ok and q045_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and q045_ok")
print("Q-045 connlines", uq45l.get("ok"), "connmove", uq45m.get("ok"), "nethighlight", uq45h.get("ok"), file=sys.stderr)
# QUEUE Q-093: the N menu, right-click › Net Actions › Hide Nets, single-layer mode and View Configuration › All
# Connections in Single Layer Mode (connswitch); saved: only the DP_P record of Nets6 says VISIBLE=FALSE
uq93 = json.load(open(os.path.join(sys.argv[6], "ui_script_connswitch.json")))
_q93n = _cfb_stream(os.path.join(sys.argv[6], "sample_connswitch", "Demo.PcbDoc"), "Nets6/Data")
q093_hidden = sorted(c.split(b"|")[0].decode("latin1") for c in _q93n.split(b"|NAME=")[1:] if b"|VISIBLE=FALSE" in c)
q093_ok = q093_hidden == ["DP_P"] and uq93.get("ok") is True and uq93.get("steps_done") == uq93.get("steps_total")
sheets_ok = sheets_ok and q093_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and q093_ok")
print("Q-093 connswitch", uq93.get("ok"), uq93.get("steps_done"), "/", uq93.get("steps_total"), "hidden", q093_hidden, file=sys.stderr)
# QUEUE Q-091 (R3, MCP server): ui-script mcp_m1 is an MCP client that starts the installed binary with --mcp and
# drives it through tool calls only (its 26 steps are in the report). Checked here: what the tools SAVED – the new
# project's sheet holds 20 RES annotated R1 … R20, 21 wires, the two net labels and the two power ports; the board
# document exists; the outputs of the sample board are in its outputs folder; nothing was written above the project.
umcp = json.load(open(os.path.join(sys.argv[6], "ui_script_mcp_m1.json")))
_mcpd = os.path.join(sys.argv[6], "sample_mcp")
_mcpp = os.path.join(_mcpd, "McpWork", "M1", "Main.SchDoc")
_mcp = open(_mcpp, "rb").read() if os.path.isfile(_mcpp) else b""
_mcpjf = os.path.join(_mcpd, "McpWork", "M1", "M1.PrjPcb")
_mcpj = open(_mcpjf, "rb").read() if os.path.isfile(_mcpjf) else b""
_mcp_recs = [r.split(b"\x00")[0] + b"|" for r in _mcp.split(b"|RECORD=")[1:]]
_mcp_txt = lambda n: sorted((_pm15_get(r, b"Text") or b"").decode() for r in _mcp_recs if r.startswith(n))
mcp_saved = [sum(1 for r in _mcp_recs if r.startswith(b"1|") and _pm15_get(r, b"LibReference") == b"RES") == 20,
             _mcp_txt(b"34|") == sorted(f"R{i}" for i in range(1, 21)),
             sum(1 for r in _mcp_recs if r.startswith(b"27|")) == 21,
             _mcp_txt(b"25|") == ["MID_A", "MID_B"],
             _mcp_txt(b"17|") == ["GND", "GND", "VCC"],
             os.path.isfile(os.path.join(_mcpd, "McpWork", "M1", "Main.PcbDoc")) and os.path.isdir(os.path.join(_mcpd, "McpWork", "M1", "Project Outputs for M1", "Gerber")),
             os.path.isdir(os.path.join(_mcpd, "Project Outputs for Demo", "Gerber")),
             not os.path.exists(os.path.join(_mcpd, "McpWork", "Escaped.SchDoc")),
             # Q-162 (D-079): create_project without a location wrote into <Documents>/Tracetium/Projects (the test's
             # Documents folder), and nothing went into the folder that is neither that nor an --mcp-root folder
             os.path.isfile(os.path.join(_mcpd, "McpDocuments", "Tracetium", "Projects", "First", "First.PrjPcb")),
             os.path.isdir(os.path.join(_mcpd, "McpOutside")) and not os.listdir(os.path.join(_mcpd, "McpOutside")),
             # Q-442: the project file does not end with a document section (the reference tool leaves out a sheet there)
             b"\r\n[Document2]\r\n" in _mcpj and b"\r\n[Configuration1]\r\nName=\r\n" in _mcpj and _mcpj.rfind(b"\r\n[Document") < _mcpj.rfind(b"\r\n[")]
mcp_ok = mcp_saved == [True] * 11 and umcp.get("ok") is True and umcp.get("steps_done") == umcp.get("steps_total")
sheets_ok = sheets_ok and mcp_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and mcp_ok")
print("Q-091 mcp_m1", umcp.get("ok"), f'{umcp.get("steps_done")}/{umcp.get("steps_total")}', "saved", mcp_saved, file=sys.stderr)
# QUEUE Q-091 phase 9 (the MCP tools on a native KiCad project): ui-script mcp_kicad is an MCP client like mcp_m1; its
# project is the KiCad sample in a folder of its own. Checked here: what the tools SAVED - load.kicad_sch keeps its
# format line and holds R4 = 5k6, the label SENSE and one more wire, and no power symbol (that save was refused);
# demo.kicad_pcb keeps its format line and holds one more via, one more segment and a second zone (the new pour is
# saved since Q-120 part 4; the save with a free pad on the board was refused); the root sheet and the project file keep their text; the Gerber files are in the project's own
# outputs folder.
umcpk = json.load(open(os.path.join(sys.argv[6], "ui_script_mcp_kicad.json")))
_mcpkd = os.path.join(sys.argv[6], "sample_mcp_kicad")
_mcpk = lambda n: open(os.path.join(_mcpkd, n), "rb").read().replace(b"\r", b"").decode("utf-8") if os.path.isfile(os.path.join(_mcpkd, n)) else ""
_mcpkl, _mcpkb, _mcpkr = _mcpk("load.kicad_sch"), _mcpk("demo.kicad_pcb"), _mcpk("demo.kicad_sch")
mcpk_saved = [_mcpkl.startswith("(kicad_sch (version 20230121) (generator eeschema)"),
              '(property "Value" "5k6"' in _mcpkl and '"4k7"' not in _mcpkl,
              _mcpkl.count('(label "SENSE"') == 1 and _mcpkl.count("(wire (pts") == 3,
              "power:" not in _mcpkl and _mcpkl.count("(global_label ") == 0,
              _mcpkb.startswith("(kicad_pcb (version 20221018) (generator pcbnew)"),
              _mcpkb.count("(via ") == 2 and _mcpkb.count("(segment ") == 7 and _mcpkb.count("(zone ") == 2 and "(pad \"MH1\"" not in _mcpkb,
              _mcpkr.count("(wire (pts") == 9 and _mcpkr.count("(label ") == 2 and _mcpk("demo.kicad_pro").count("\n") == 6,
              os.path.isfile(os.path.join(_mcpkd, "Project Outputs for demo", "Gerber", "copper_l1.gbr"))]
mcpk_ok = mcpk_saved == [True] * 8 and umcpk.get("ok") is True and umcpk.get("steps_done") == umcpk.get("steps_total")
sheets_ok = sheets_ok and mcpk_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and mcpk_ok")
print("Q-091 mcp_kicad", umcpk.get("ok"), f'{umcpk.get("steps_done")}/{umcpk.get("steps_total")}', "saved", mcpk_saved, file=sys.stderr)
# QUEUE Q-302 step 4 + Q-330 (R14 phases 1 and 3, MCP footprint_wizard + create_symbol): ui-script mcp_lib is an MCP
# client like mcp_m1. Checked here: what the tools SAVED - the new project lists the footprint library footprint_wizard
# made and the schematic library create_symbol made, the footprint library holds Chip 0805, SOIC-8, SOT-23 and QFN-16,
# CAP and LED carry the Chip 0805 footprint model, the sheet holds two CAP and one LED annotated C1, C2, D1, and the
# board holds the three parts with that footprint from Lib.PcbLib. Q-301 step 8: import_library_items put C_0603_v7
# (.kicad_mod) into Lib.PcbLib and TWO_PIN (.kicad_sym) into Lib.SchLib with that footprint model.
# Q-377: the parts create_symbol made keep their solid body (RECORD=14) before the first binary pin record (kind byte 1)
# in the part's Data stream - a sheet is painted in record order, a body after the pins covered the pin names.
def _q377_body_first(d):
    o, i, body, pin = 0, 0, None, None
    while o + 4 <= len(d):
        n, k = int.from_bytes(d[o:o + 3], "little"), d[o + 3]
        if k == 1 and pin is None:
            pin = i
        if k == 0 and body is None and d[o + 4:o + 4 + n].startswith(b"|RECORD=14|"):
            body = i
        o += 4 + n
        i += 1
    return body is not None and pin is not None and body < pin
# Q-329: the part's comment is its record 41 right after the designator (34); a part without one keeps "*".
def _q329_comment(d, text):
    r = d.split(b"|RECORD=34|")[-1].partition(b"\x00")[2][4:].split(b"\x00")[0]
    return r.startswith(b"|RECORD=41|INDEXINSHEET=-1|OWNERPARTID=-1|") and b"|COLOR=8388608|FONTID=1|" + text + b"|NAME=Comment|UNIQUEID=" in r
umlib = json.load(open(os.path.join(sys.argv[6], "ui_script_mcp_lib.json")))
_mlibd = os.path.join(sys.argv[6], "sample_mcp_lib", "McpWork", "Lib")
_mlibf = lambda n: os.path.join(_mlibd, n)
_mlibl = _mlibf("Lib.SchLib")
_mlibs = open(_mlibf("Main.SchDoc"), "rb").read() if os.path.isfile(_mlibf("Main.SchDoc")) else b""
_mlibr = [r.split(b"\x00")[0] + b"|" for r in _mlibs.split(b"|RECORD=")[1:]]
_mlibp = open(_mlibf("Lib.PrjPcb"), encoding="latin1").read() if os.path.isfile(_mlibf("Lib.PrjPcb")) else ""
_mlibc = _cfb_stream(_mlibf("Main.PcbDoc"), "Components6/Data") if os.path.isfile(_mlibf("Main.PcbDoc")) else b""
mlib_saved = ["DocumentPath=Lib.SchLib" in _mlibp, "DocumentPath=Lib.PcbLib" in _mlibp,
              os.path.isfile(_mlibf("Lib.PcbLib")) and all(len(_cfb_stream(_mlibf("Lib.PcbLib"), n + "/Data")) > 0 for n in ("CAPC2013X60N", "SOIC127P600X175-8N", "SOT23_3N", "QFN16_EP")),
              os.path.isfile(_mlibl) and all(b"|modelname=capc2013x60n" in _cfb_stream(_mlibl, n + "/Data").lower() for n in ("CAP", "LED")),
              sorted((_pm15_get(r, b"LibReference") or b"").decode() for r in _mlibr if r.startswith(b"1|")) == ["CAP", "CAP", "LED"],
              sorted((_pm15_get(r, b"Text") or b"").decode() for r in _mlibr if r.startswith(b"34|")) == ["C1", "C2", "D1"],
              _mlibc.count(b"|PATTERN=CAPC2013X60N|") == 3 and _mlibc.count(b"|SOURCEFOOTPRINTLIBRARY=Lib.PcbLib|") == 3,
              os.path.isfile(_mlibf("Lib.PcbLib")) and len(_cfb_stream(_mlibf("Lib.PcbLib"), "C_0603_v7/Data")) > 0,
              os.path.isfile(_mlibl) and b"|modelname=c_0603_v7" in _cfb_stream(_mlibl, "TWO_PIN/Data").lower(),
              os.path.isfile(_mlibl) and all(_q377_body_first(_cfb_stream(_mlibl, n + "/Data")) for n in ("CAP", "LED")),
              os.path.isfile(_mlibl) and all(_q329_comment(_cfb_stream(_mlibl, n + "/Data"), t) for n, t in (("CAP", b"TEXT=100n"), ("LED", b"TEXT=*"), ("TWO_PIN", b"TEXT=TWO_PIN")))]
# the impedance tools: the ESR they were given and the load are in the setup saved beside the sample
_mlibz = os.path.join(sys.argv[6], "sample_mcp_lib", "PowerPlanes", "PowerPlanes.TrPdn")
_mlibz = json.load(open(_mlibz, encoding="utf-8")).get("impedance", []) if os.path.isfile(_mlibz) else []
mlib_saved.append(len(_mlibz) == 1 and _mlibz[0]["load"]["designator"] == "U1" and [c["esr_uohm"] for c in _mlibz[0]["capacitors"]] == [5000, 20000, 20000, 20000])
mlib_ok = mlib_saved == [True] * 12 and umlib.get("ok") is True and umlib.get("steps_done") == umlib.get("steps_total")
sheets_ok = sheets_ok and mlib_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and mlib_ok")
print("Q-302/Q-330 mcp_lib", umlib.get("ok"), f'{umlib.get("steps_done")}/{umlib.get("steps_total")}', "saved", mlib_saved, file=sys.stderr)
# QUEUE Q-430: ui-script mcp_harness is an MCP client that calls harness_library_summary, connector_family, mating_parts
# and contact_options of the installed app on the synthetic board and harness library of hlmate, without and with the
# library in Preferences. The tools only read: the board and the library keep the bytes this script wrote (LF line ends;
# install_test.ps1 writes CRLF and checks that text's hashes).
import hashlib as _mhl_hash
umhl = json.load(open(os.path.join(sys.argv[6], "ui_script_mcp_harness.json")))
_mhl_sha = lambda n: _mhl_hash.sha256(open(os.path.join(sys.argv[6], "sample_mcp_harness", n), "rb").read()).hexdigest() if os.path.isfile(os.path.join(sys.argv[6], "sample_mcp_harness", n)) else ""
mhl_same = [_mhl_sha("demo.kicad_pcb") == "836f26096336650affc725629d02f3171c33f5690d3d29d938d460f774c8123d",
            _mhl_sha("Syn.TrHlib") == "c3bbb32795b05bf621a80607d31774fa9385d513c874dd8756177122e58c7f78"]
mhl_ok = mhl_same == [True] * 2 and umhl.get("ok") is True and umhl.get("steps_done") == umhl.get("steps_total") == 7
sheets_ok = sheets_ok and mhl_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and mhl_ok")
print("Q-430 mcp_harness", umhl.get("ok"), f'{umhl.get("steps_done")}/{umhl.get("steps_total")}', "unchanged", mhl_same, file=sys.stderr)
# QUEUE Q-094 phases 2, 3, 5, 6: a native KiCad project opened by path, its sheets (kicad_sch) and its board (kicad_pcb).
# kicad_sch drags R4 on the child sheet and saves: load.kicad_sch must be the patched KiCad file (same format line,
# the symbol and its value field 7.62 mm further left, the two wires re-shaped into four). Then a field is added to
# R4, saved, renamed to MPN and saved: the file holds the field once, under its new name. kicad_pcb drags the via
# 2 mm down with the router and saves: demo.kicad_pcb keeps its format line, its four footprints and its zone, the
# via stands at (118, 66) with its size and drill as written before, seven track pieces are left. The project file
# and the root sheet keep their bytes: SHA-256 of the text without carriage returns
import hashlib
uq94s = json.load(open(os.path.join(sys.argv[6], "ui_script_kicad_sch.json")))
uq94p = json.load(open(os.path.join(sys.argv[6], "ui_script_kicad_pcb.json")))
_q94want = {"demo.kicad_pro": "3e1477ed63129b0b3b93e6e5f6f297863fbf7f3f9a361b2ada28be73223f5098", "demo.kicad_sch": "0c17bdc99e6f479818be71b48895d2be9962fda09c7ec19c4c489de31cd8e707"}
_q94dir = os.path.join(sys.argv[6], "sample_kicad")
kicad_untouched = [hashlib.sha256(open(os.path.join(_q94dir, n), "rb").read().replace(b"\r", b"")).hexdigest() == h for n, h in sorted(_q94want.items())]
_q94load = open(os.path.join(_q94dir, "load.kicad_sch"), "rb").read().replace(b"\r", b"").decode("utf-8")
kicad_saved = [_q94load.startswith("(kicad_sch (version 20230121) (generator eeschema)"), '(symbol (lib_id "syn:R") (at 93.98 54.61 0) (unit 1)' in _q94load, '(property "Value" "4k7" (at 96.52 55.88 0)' in _q94load, _q94load.count("(wire (pts") == 4, _q94load.count("(uuid ") == 11, _q94load.count('(property "MPN" "" (at 93.98 54.61 ') == 1 and "Parameter1" not in _q94load]
_q94pcb = open(os.path.join(_q94dir, "demo.kicad_pcb"), "rb").read().replace(b"\r", b"").decode("utf-8")
# (QUEUE Q-120: the dragged via keeps its list - the id it had in the file; the router rebuilds a dragged via and
# its tracks as new objects, the writer gives each the list of the deleted object it replaces)
# Q-115: the via placed on the 0.5 mm grid at (104.5, 70.5) mm is saved with exactly these numbers (a KiCad board keeps
# the window's points on its 1 nm grid; the nearest points of the 1e-4 mil grid of a PcbDoc are 104.49999928 / 70.50000124)
kicad_board_saved = [_q94pcb.startswith("(kicad_pcb (version 20221018) (generator pcbnew)"), '(via (at 118 66) (size 0.8) (drill 0.4) (layers "F.Cu" "B.Cu") (net 3) (tstamp 30000000-0000-4000-8000-000000000056))' in _q94pcb, _q94pcb.count("(via ") == 2 and "(via (at 104.5 70.5) (size " in _q94pcb, _q94pcb.count("(segment ") == 7, _q94pcb.count("(footprint ") == 4, '(zone (net 1) (net_name "GND") (layer "B.Cu")' in _q94pcb, "(at 110 60 90)" in _q94pcb]
kicad_files = sorted(n for n in os.listdir(_q94dir) if "kicad" in n.lower())
q094_ok = all(u.get("ok") is True and u.get("steps_done") == u.get("steps_total") for u in (uq94s, uq94p)) and kicad_untouched == [True] * 2 and kicad_saved == [True] * 6 and kicad_board_saved == [True] * 7 and kicad_files == ["demo.kicad_pcb", "demo.kicad_pro", "demo.kicad_sch", "load.kicad_sch"]
sheets_ok = sheets_ok and q094_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and q094_ok")
print("Q-094 kicad_sch", uq94s.get("ok"), "kicad_pcb", uq94p.get("ok"), "saved sheet", kicad_saved, "saved board", kicad_board_saved, "files untouched", kicad_untouched, kicad_files, file=sys.stderr)
# QUEUE Q-094 phase 5, turned symbols (kicad_turn, the same sample in its own folder): R3 of the root sheet turned with
# Space and mirrored with X, then Ctrl+S – the saved demo.kicad_sch keeps its format line and R1, R3 has the new angle
# (a resistor mirrored after a quarter turn is the resistor turned the other way: 270, no mirror list) and its two
# shown fields went round with it – the editor keeps their side through the mirror, the file stores the side in the
# symbol's frame: both read `(justify right)` now (a file that kept `left` shows them on the other side of their
# anchors once it is opened again); the child sheet keeps its bytes
uq94t = json.load(open(os.path.join(sys.argv[6], "ui_script_kicad_turn.json")))
_q94tdir = os.path.join(sys.argv[6], "sample_kicad_turn")
_q94troot = open(os.path.join(_q94tdir, "demo.kicad_sch"), "rb").read().replace(b"\r", b"").decode("utf-8")
kicad_turned = [_q94troot.startswith("(kicad_sch (version 20230121) (generator eeschema)"), '(symbol (lib_id "syn:R") (at 114.3 72.39 270) (unit 1)' in _q94troot, '(property "Reference" "R3" (at 115.57 69.85 0)' in _q94troot, '(property "Value" "1k" (at 113.03 69.85 0)' in _q94troot, '(symbol (lib_id "syn:R") (at 101.6 54.61 0) (unit 1)' in _q94troot, _q94troot.count("(mirror ") == 0, _q94troot.count("(justify right)") == 2, hashlib.sha256(open(os.path.join(_q94tdir, "load.kicad_sch"), "rb").read().replace(b"\r", b"")).hexdigest() == "7eb57632dba0cbd1a4aeacc9011840a8a540a088b350cc1563c19141bb115a47"]
q094t_ok = uq94t.get("ok") is True and uq94t.get("steps_done") == uq94t.get("steps_total") and kicad_turned == [True] * 8
sheets_ok = sheets_ok and q094t_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and q094t_ok")
print("Q-094 kicad_turn", uq94t.get("ok"), f'{uq94t.get("steps_done")}/{uq94t.get("steps_total")}', "saved sheet", kicad_turned, file=sys.stderr)
# QUEUE Q-094 phase 6, a footprint moved to the other side (kicad_flip, the KiCad sample with its board in its own
# folder): R1 (front) set to Bottom Layer and R2 (back) set to Top Layer in Properties, then Ctrl+S – the saved
# demo.kicad_pcb keeps its format line; R1 is a footprint of the back (layer B.Cu, its texts on B.* with the y
# negated, the angle negated and `(justify mirror)`, its pads on B.Cu / B.Paste / B.Mask), R2 a footprint of the
# front (angle 180 - 180, no mirror word, pads at 180 - 180); the whole file is the expected text (every other list
# keeps its bytes) and the three other files of the project keep theirs
uq94f = json.load(open(os.path.join(sys.argv[6], "ui_script_kicad_flip.json")))
_q94fdir = os.path.join(sys.argv[6], "sample_kicad_flip")
_q94f = lambda n: open(os.path.join(_q94fdir, n), "rb").read().replace(b"\r", b"")
_q94fpcb = _q94f("demo.kicad_pcb").decode("utf-8")
kicad_flipped = [_q94fpcb.startswith("(kicad_pcb (version 20221018) (generator pcbnew)"),
                 '(footprint "syn:R_0603" (layer "B.Cu")\n    (tstamp 30000000-0000-4000-8000-000000000001)\n    (at 110 60 90)' in _q94fpcb,
                 '(fp_text reference "R1" (at 0 1.43 270) (layer "B.SilkS")\n        (effects (font (size 1 1) (thickness 0.15)) (justify mirror))' in _q94fpcb,
                 '(pad "1" smd roundrect (at -0.825 0 90) (size 0.8 0.95) (layers "B.Cu" "B.Paste" "B.Mask") (roundrect_rratio 0.25)\n      (net 2 "VIN")' in _q94fpcb,
                 '(footprint "syn:R_0603" (layer "F.Cu")\n    (tstamp 30000000-0000-4000-8000-000000000011)\n    (at 120 60 0)' in _q94fpcb,
                 '(fp_text reference "R2" (at 0 -1.43) (layer "F.SilkS")\n        (effects (font (size 1 1) (thickness 0.15)))' in _q94fpcb,
                 '(pad "2" smd roundrect (at 0.825 0 0) (size 0.8 0.95) (layers "F.Cu" "F.Paste" "F.Mask") (roundrect_rratio 0.25)\n      (net 1 "GND")' in _q94fpcb,
                 _q94fpcb.count("(justify mirror)") == 2,
                 hashlib.sha256(_q94fpcb.encode("utf-8")).hexdigest() == "2ec16699c78c5d0afacf364eb9ad6193ff825c673dec45837ddd308243d288d1",
                 [hashlib.sha256(_q94f(n)).hexdigest() for n in ("demo.kicad_pro", "demo.kicad_sch", "load.kicad_sch")] == ["3e1477ed63129b0b3b93e6e5f6f297863fbf7f3f9a361b2ada28be73223f5098", "0c17bdc99e6f479818be71b48895d2be9962fda09c7ec19c4c489de31cd8e707", "7eb57632dba0cbd1a4aeacc9011840a8a540a088b350cc1563c19141bb115a47"]]
q094f_ok = uq94f.get("ok") is True and uq94f.get("steps_done") == uq94f.get("steps_total") and kicad_flipped == [True] * 10
sheets_ok = sheets_ok and q094f_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and q094f_ok")
print("Q-094 kicad_flip", uq94f.get("ok"), f'{uq94f.get("steps_done")}/{uq94f.get("steps_total")}', "saved board", kicad_flipped, file=sys.stderr)
# QUEUE Q-094, a board with a writing defect of the other program (kicad_glued; a board of its own, opened alone):
# glued.kicad_pcb holds `(curved_edges no)filter_ratio 0.9)` twice (an opening parenthesis is missing – a 9.0 release
# wrote that into a public demo board and the other program's tools load it). The via dragged 2 mm down, Ctrl+S – the
# saved file keeps its format lines and both defect places, the via is at its new point with its tracks re-shaped by
# the router; everything before the tracks (the footprints with the defect) and the zone after them keep their bytes
uq94g = json.load(open(os.path.join(sys.argv[6], "ui_script_kicad_glued.json")))
_q94gpcb = open(os.path.join(sys.argv[6], "sample_kicad_glued", "glued.kicad_pcb"), "rb").read().replace(b"\r", b"").decode("utf-8")
kicad_glued = [_q94gpcb.startswith('(kicad_pcb\n\t(version 20260206)\n\t(generator "pcbnew")\n\t(generator_version "10.0")'),
               _q94gpcb.count("\t\t\t\t(curved_edges no)filter_ratio 0.9)\n\t\t\t(enabled yes)") == 2,
               _q94gpcb.count(")") - _q94gpcb.count("(") == 2,
               "\t(via\n\t\t(at 118 66)\n" in _q94gpcb and _q94gpcb.count("\t(via\n") == 1,
               hashlib.sha256(_q94gpcb[:_q94gpcb.index("\t(segment\n")].encode("utf-8")).hexdigest() == "dfbeaedbe943cfedc5f7ea8f13de7cdfaee63f6eeb9d89acebb4001db5ebea3a",
               hashlib.sha256(_q94gpcb[_q94gpcb.index("\t(zone\n"):].encode("utf-8")).hexdigest() == "11e8bd5349479ce37e559c81f33f3c48237030e70488c3b626a0c7668406f098"]
q094g_ok = uq94g.get("ok") is True and uq94g.get("steps_done") == uq94g.get("steps_total") and kicad_glued == [True] * 6
sheets_ok = sheets_ok and q094g_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and q094g_ok")
print("Q-094 kicad_glued", uq94g.get("ok"), f'{uq94g.get("steps_done")}/{uq94g.get("steps_total")}', "saved board", kicad_glued, file=sys.stderr)
# QUEUE Q-120 part 4 (kicad_gfx; graphics, texts and zones saved into a KiCad board – the synthetic board with its zone
# FILLED, in a folder of its own): on F.SilkS a line (101, 74) – (105, 74) mm and a string at (101, 60) mm placed, the
# file's own text dragged 2 mm up, the zone dragged 2 mm right, a second zone placed on F.Cu, Ctrl+S. The saved file
# keeps its format line; the line is a gr_line and the string a gr_text in the file's own form (the string anchored at
# its lower left corner); the file's text and the zone outline are at their new places; the moved zone lost its
# stored fill (no filled_polygon, no `fill yes`) and a second zone list is there. Part 4c: R1 copied and pasted 8 mm
# below itself is a third resistor footprint list – a copy of R1's list under the reference R3 with ids of its own
uq120g = json.load(open(os.path.join(sys.argv[6], "ui_script_kicad_gfx.json")))
_q120g = open(os.path.join(sys.argv[6], "sample_kicad_gfx", "demo.kicad_pcb"), "rb").read().replace(b"\r", b"").decode("utf-8")
kicad_gfx = [_q120g.startswith("(kicad_pcb (version 20221018) (generator pcbnew)"),
             '  (gr_line (start 101 74) (end 105 74)\n    (stroke (width 0.254) (type solid)) (layer "F.SilkS") (tstamp ' in _q120g,
             '  (gr_text "String" (at 101 60) (layer "F.SilkS") (tstamp ' in _q120g and _q120g.count("(justify left bottom))") == 1,
             '  (gr_text "Tracetium" (at 115 71) (layer "F.SilkS") (tstamp 30000000-0000-4000-8000-000000000047)' in _q120g,
             "(xy 103 51)\n        (xy 118 51)\n        (xy 118 56)\n        (xy 103 56)" in _q120g,
             "(filled_polygon" not in _q120g and "(fill yes" not in _q120g and _q120g.count("(fill (thermal_gap 0.5) (thermal_bridge_width 0.5))") == 2,
             _q120g.count("  (zone (net ") == 2 and '  (zone (net 0) (net_name "") (layer "F.Cu") (tstamp ' in _q120g and "(xy 118 66)\n        (xy 128 66)\n        (xy 128 74)\n        (xy 118 74)" in _q120g,
             _q120g.count("(footprint ") == 5 and _q120g.count("(segment ") == 6 and _q120g.count("(gr_line ") == 5 and _q120g.count("(gr_text ") == 2,
             _q120g.count('  (footprint "syn:R_0603" (layer "F.Cu")\n') == 2 and "    (at 110 68 90)\n" in _q120g and '    (fp_text reference "R3" (at 0 -1.43 90) (layer "F.SilkS")' in _q120g and _q120g.count("tstamp 30000000-0000-4000-8000-000000000001)") == 1]
q120g_ok = uq120g.get("ok") is True and uq120g.get("steps_done") == uq120g.get("steps_total") and kicad_gfx == [True] * 9
sheets_ok = sheets_ok and q120g_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and q120g_ok")
print("Q-120 kicad_gfx", uq120g.get("ok"), f'{uq120g.get("steps_done")}/{uq120g.get("steps_total")}', "saved board", kicad_gfx, file=sys.stderr)
# QUEUE Q-120 part 5 (kicad_eco; Design › Update PCB Document on a KiCad project – two sheets with R1 … R4, a board
# with R1, R2, J1 and H1 and the footprint library folder syn.pretty named by an fp-lib-table): the change order of
# 13 rows validated, the two removals enabled, executed, Ctrl+S, the project closed and opened again – no differences.
# The saved board keeps its format line and holds four syn:R_0603 footprints (two of them new, from the library file,
# under the references R3 and R4 – the library's placeholder REF** is nowhere), each linked to its symbol by a path,
# and neither the connector nor the slot footprint; the copper of the board is all there (6 segments, the via, the
# zone); the pads of R3 and R4 carry the nets of the sheets and both footprints the paths of their symbols. The sheets,
# the project file, the library table and the library footprint keep their bytes (SHA-256 without carriage returns)
uq120e = json.load(open(os.path.join(sys.argv[6], "ui_script_kicad_eco.json")))
_q120edir = os.path.join(sys.argv[6], "sample_kicad_eco")
_q120e = open(os.path.join(_q120edir, "demo.kicad_pcb"), "rb").read().replace(b"\r", b"").decode("utf-8")
_q120ewant = {"demo.kicad_pro": "3e1477ed63129b0b3b93e6e5f6f297863fbf7f3f9a361b2ada28be73223f5098", "demo.kicad_sch": "0c17bdc99e6f479818be71b48895d2be9962fda09c7ec19c4c489de31cd8e707", "load.kicad_sch": "7eb57632dba0cbd1a4aeacc9011840a8a540a088b350cc1563c19141bb115a47", "fp-lib-table": "bfd4449da6584b774363513bdcf7ad349e16a03569e22ca35c1b67dc53287982", "syn.pretty/R_0603.kicad_mod": "38392476fe930bbbf914b06509b40f77c5522173ae84424d760603b06f899b54"}
kicad_eco_untouched = [hashlib.sha256(open(os.path.join(_q120edir, n), "rb").read().replace(b"\r", b"")).hexdigest() == h for n, h in sorted(_q120ewant.items())]
kicad_eco = [_q120e.startswith("(kicad_pcb (version 20221018) (generator pcbnew)"),
             _q120e.count('(footprint "syn:R_0603"') == 4 and _q120e.count("(footprint ") == 4,
             "syn:Slot" not in _q120e and "syn:PinHeader_1x02" not in _q120e,
             _q120e.count('(path "/') == 4,
             "REF**" not in _q120e and all(_q120e.count(f'(fp_text reference "{r}"') == 1 for r in ("R1", "R2", "R3", "R4")),
             _q120e.count('(descr "Resistor 0603")') == 2,
             _q120e.count("(segment ") == 6 and _q120e.count("(via ") == 1 and _q120e.count("(zone ") == 1,
             _q120e.count('(roundrect_rratio 0.25) (net 3 "/VOUT") (tstamp ') == 2 and _q120e.count('(roundrect_rratio 0.25) (net 1 "GND") (tstamp ') == 2,
             '    (path "/20000000-0000-4000-8000-000000000103")\n' in _q120e and '    (path "/10000000-0000-4000-8000-0000000000aa/20000000-0000-4000-8000-000000000304")\n' in _q120e]
q120e_ok = uq120e.get("ok") is True and uq120e.get("steps_done") == uq120e.get("steps_total") and kicad_eco == [True] * 9 and kicad_eco_untouched == [True] * 5
sheets_ok = sheets_ok and q120e_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and q120e_ok")
print("Q-120 kicad_eco", uq120e.get("ok"), f'{uq120e.get("steps_done")}/{uq120e.get("steps_total")}', "saved board", kicad_eco, "files untouched", kicad_eco_untouched, file=sys.stderr)
# QUEUE Q-094 phase 5, new symbols (kicad_paste, the same sample in its own folder): R3 of the root sheet copied with
# Ctrl+C and pasted with Ctrl+V 12.7 mm to its right, then Ctrl+S – the saved demo.kicad_sch keeps its format line and
# holds a fourth resistor list at the new place: a copy of a list of the file (its dialect, the fields of R3), R3 itself
# where it was; the reference R3 is there twice (the user letters the copy) and no uuid of a symbol or pin is used
# twice more than before (three new ones: the symbol and its two pins); the file is longer by exactly the lines of
# one resistor list; the child sheet keeps its bytes
uq94v = json.load(open(os.path.join(sys.argv[6], "ui_script_kicad_paste.json")))
_q94vdir = os.path.join(sys.argv[6], "sample_kicad_paste")
_q94vroot = open(os.path.join(_q94vdir, "demo.kicad_sch"), "rb").read().replace(b"\r", b"").decode("utf-8")
kicad_pasted = [_q94vroot.startswith("(kicad_sch (version 20230121) (generator eeschema)"), _q94vroot.count('(symbol (lib_id "syn:R")') == 4, '(symbol (lib_id "syn:R") (at 127 72.39 0) (unit 1)' in _q94vroot, '(symbol (lib_id "syn:R") (at 114.3 72.39 0) (unit 1)' in _q94vroot, _q94vroot.count('(property "Reference" "R3"') == 2, _q94vroot.count('(reference "R3") (unit 1)') == 2, len(set(__import__("re").findall(r"\(uuid ([0-9a-f-]+)\)", _q94vroot))) == 28, _q94vroot.count("\n") == 288, hashlib.sha256(open(os.path.join(_q94vdir, "load.kicad_sch"), "rb").read().replace(b"\r", b"")).hexdigest() == "7eb57632dba0cbd1a4aeacc9011840a8a540a088b350cc1563c19141bb115a47"]
q094v_ok = uq94v.get("ok") is True and uq94v.get("steps_done") == uq94v.get("steps_total") and kicad_pasted == [True] * 9
sheets_ok = sheets_ok and q094v_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and q094v_ok")
print("Q-094 kicad_paste", uq94v.get("ok"), f'{uq94v.get("steps_done")}/{uq94v.get("steps_total")}', "saved sheet", kicad_pasted, file=sys.stderr)
# QUEUE Q-120, Place › Part on a KiCad sheet (kicad_place, the same sample in its own folder with a symbol library
# `parts` named by the project's sym-lib-table): LED_RED (a derived symbol of the library), syn:R (a symbol the sheet
# embeds) and VBUS (a power symbol of the library) placed through the Place Part window, then Ctrl+S – the saved
# demo.kicad_sch keeps its format line and holds the three new symbol lists at the clicked places (unlettered: D?, R?;
# the power symbol numbered behind the sheet's last one), the two library symbols it did not hold embedded once each
# (the derived one written out whole: no `extends`), eight new uuids (three symbols, five pins) and exactly the lines
# of those five lists more; the child sheet and the library file keep their bytes
uq120p = json.load(open(os.path.join(sys.argv[6], "ui_script_kicad_place.json")))
_q120pdir = os.path.join(sys.argv[6], "sample_kicad_place")
_q120proot = open(os.path.join(_q120pdir, "demo.kicad_sch"), "rb").read().replace(b"\r", b"").decode("utf-8")
_q120psha = lambda n: hashlib.sha256(open(os.path.join(_q120pdir, n), "rb").read().replace(b"\r", b"")).hexdigest()
kicad_placed = [_q120proot.startswith("(kicad_sch (version 20230121) (generator eeschema)"), '(symbol (lib_id "parts:LED_RED") (at 127 72.39 0) (unit 1)' in _q120proot, '(symbol (lib_id "syn:R") (at 139.7 72.39 0) (unit 1)' in _q120proot, '(symbol (lib_id "parts:VBUS") (at 127 83.82 0) (unit 1)' in _q120proot, _q120proot.count('(symbol (lib_id "syn:R")') == 4, _q120proot.count('(symbol "parts:LED_RED"') == 1 and _q120proot.count('(symbol "LED_RED_1_1"') == 1 and _q120proot.count('(symbol "parts:VBUS"') == 1, _q120proot.count("extends") == 0, _q120proot.count('(reference "D?") (unit 1)') == 1 and _q120proot.count('(reference "R?") (unit 1)') == 1 and _q120proot.count('(reference "#PWR02") (unit 1)') == 1, len(set(__import__("re").findall(r"\(uuid ([0-9a-f-]+)\)", _q120proot))) == 33, _q120proot.count("\n") == 417, _q120psha("load.kicad_sch") == "7eb57632dba0cbd1a4aeacc9011840a8a540a088b350cc1563c19141bb115a47", _q120psha("parts.kicad_sym") == "77728e64dd6013e3b9a1c245a3cc9860085ef1147d24594acf858a71cce7ec71"]
q120p_ok = uq120p.get("ok") is True and uq120p.get("steps_done") == uq120p.get("steps_total") and kicad_placed == [True] * 12
sheets_ok = sheets_ok and q120p_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and q120p_ok")
print("Q-120 kicad_place", uq120p.get("ok"), f'{uq120p.get("steps_done")}/{uq120p.get("steps_total")}', "saved sheet", kicad_placed, file=sys.stderr)
# QUEUE Q-120 part 2, Place › Sheet Entry on a sheet of the reference format (entry_place, the sample in its own
# folder): Entry1 anchored on the right edge of the sheet symbol (500 mil below its top), a click away from the symbol
# placed nothing, Entry2 on the left edge (700 mil) after Tab / Resume – the saved Top.SchDoc holds exactly two more
# entry records, each with the key set and key order of the reference files' entries (Side only when not left, no
# IOType for Unspecified, no IndexInSheet); the sample's own two entries keep their records
uq120e = json.load(open(os.path.join(sys.argv[6], "ui_script_entry_place.json")))
_q120etop = open(os.path.join(sys.argv[6], "sample_entry_place", "Top.SchDoc"), "rb").read()
_q120erecs = [m.group().decode("latin-1") for m in _re.finditer(rb"\|RECORD=16[^\x00]*", _q120etop)]
_q120etail = r"\|Color=128\|AreaColor=8454143\|TextColor=128\|TextFontID=1\|TextStyle=Full\|Name=%s\|UniqueID=[A-Z]{8}\|ArrowKind=Block & Triangle"
entry_placed = [len(_q120erecs) == 4, sum(1 for r in _q120erecs if _re.fullmatch(r"\|RECORD=16\|OwnerIndex=1\|OwnerPartId=-1\|Side=1\|DistanceFromTop=5" + _q120etail % "Entry1", r)) == 1, sum(1 for r in _q120erecs if _re.fullmatch(r"\|RECORD=16\|OwnerIndex=1\|OwnerPartId=-1\|DistanceFromTop=7" + _q120etail % "Entry2", r)) == 1, "|RECORD=16|OwnerIndex=1|Side=0|DistanceFromTop=8|Name=IN_POS|IOType=1|Color=128|AreaColor=8454143|TextColor=128" in _q120erecs, "|RECORD=16|OwnerIndex=1|Side=1|DistanceFromTop=2|Name=LIN_TX|IOType=2|Color=128|AreaColor=8454143|TextColor=128" in _q120erecs]
q120e_ok = uq120e.get("ok") is True and uq120e.get("steps_done") == uq120e.get("steps_total") and entry_placed == [True] * 5
sheets_ok = sheets_ok and q120e_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and q120e_ok")
print("Q-120 entry_place", uq120e.get("ok"), f'{uq120e.get("steps_done")}/{uq120e.get("steps_total")}', "saved records", entry_placed, file=sys.stderr)
# QUEUE Q-120 part 2, Place › Sheet Entry on a KiCad sheet (kicad_entry, the KiCad sample in its own folder): a pin
# on the top edge, the right edge and (after Tab / Resume) the bottom edge of the sheet symbol Load, then Ctrl+S – the
# saved demo.kicad_sch keeps its format line and holds three more pin lists in the sheet symbol (the angle is the
# side: 90 top, 0 right, 270 bottom; unspecified = passive), each with its own uuid, the file's own pin IN once, and
# exactly the twelve lines of those lists more; the child sheet keeps its bytes
uq120k = json.load(open(os.path.join(sys.argv[6], "ui_script_kicad_entry.json")))
_q120kdir = os.path.join(sys.argv[6], "sample_kicad_entry")
_q120kroot = open(os.path.join(_q120kdir, "demo.kicad_sch"), "rb").read().replace(b"\r", b"").decode("utf-8")
kicad_entries = [_q120kroot.startswith("(kicad_sch (version 20230121) (generator eeschema)"), '(pin "Entry1" passive (at 167.64 50.8 90)\n      (effects (font (size 1.27 1.27)) (justify right))' in _q120kroot, '(pin "Entry2" passive (at 177.8 60.96 0)\n      (effects (font (size 1.27 1.27)) (justify right))' in _q120kroot, '(pin "Entry3" passive (at 165.1 66.04 270)\n      (effects (font (size 1.27 1.27)) (justify left))' in _q120kroot, _q120kroot.count('(pin "IN" input (at 152.4 58.42 180)') == 1 and len(_re.findall(r'\(pin "[A-Za-z0-9]+" (?:input|passive) \(at ', _q120kroot)) == 4, len(set(_re.findall(r"\(uuid ([0-9a-f-]+)\)", _q120kroot))) == 28, _q120kroot.count("\n") == 274, hashlib.sha256(open(os.path.join(_q120kdir, "load.kicad_sch"), "rb").read().replace(b"\r", b"")).hexdigest() == "7eb57632dba0cbd1a4aeacc9011840a8a540a088b350cc1563c19141bb115a47"]
q120k_ok = uq120k.get("ok") is True and uq120k.get("steps_done") == uq120k.get("steps_total") and kicad_entries == [True] * 8
sheets_ok = sheets_ok and q120k_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and q120k_ok")
print("Q-120 kicad_entry", uq120k.get("ok"), f'{uq120k.get("steps_done")}/{uq120k.get("steps_total")}', "saved sheet", kicad_entries, file=sys.stderr)
# QUEUE Q-094 phase 7, a sheet file used several times (kicad_inst, a sample of its own: the child sheet load.kicad_sch
# is placed twice): the second placement shown, its reference R5 set to R9, Ctrl+S – the saved load.kicad_sch is the
# original with ONE changed line, the `(reference …)` of the second placement (the symbol's own property and the first
# placement keep R4). Then the pin IN of the sheet symbol Load on the root sheet is dragged two grid steps down its
# side and saved: its `(pin …)` list holds the new point, the pin of the other sheet symbol is where it was, the wire
# still ends on the moved pin (two new pieces = eight more lines)
uq94i = json.load(open(os.path.join(sys.argv[6], "ui_script_kicad_inst.json")))
_q94idir = os.path.join(sys.argv[6], "sample_kicad_inst")
_q94iload = open(os.path.join(_q94idir, "load.kicad_sch"), "rb").read().replace(b"\r", b"").decode("utf-8")
_q94iroot = open(os.path.join(_q94idir, "demo.kicad_sch"), "rb").read().replace(b"\r", b"").decode("utf-8")
kicad_placed = [_q94iload.count('(reference "R9") (unit 1)') == 1, _q94iload.count('(reference "R4") (unit 1)') == 1, _q94iload.count('"R5"') == 0, '(property "Reference" "R4" (at 104.14' in _q94iload, hashlib.sha256(_q94iload.encode("utf-8")).hexdigest() == "d5c1027e7cfd067c0c9ccbf9e9edaed475ce8951300a39dce180802b6f541576", _q94iroot.count('(pin "IN" input (at 152.4 60.96 180)') == 1, _q94iroot.count('(pin "IN" input (at 152.4 83.82 180)') == 1, '(wire (pts (xy 146.05 60.96) (xy 152.4 60.96))' in _q94iroot, '(wire (pts (xy 139.7 58.42) (xy 146.05 58.42))' in _q94iroot, _q94iroot.count("\n") == 299]
q094i_ok = uq94i.get("ok") is True and uq94i.get("steps_done") == uq94i.get("steps_total") and kicad_placed == [True] * 10
sheets_ok = sheets_ok and q094i_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and q094i_ok")
print("Q-094 kicad_inst", uq94i.get("ok"), f'{uq94i.get("steps_done")}/{uq94i.get("steps_total")}', "saved sheet", kicad_placed, file=sys.stderr)
# QUEUE Q-094, Save Copy As + auto save + Recover on a KiCad project (autosave_kicad, then autosave_kicad_recover; the
# same sample in its own folder): R3 dragged 12.7 mm right; copy.kicad_sch (File › Save Copy As…) keeps the format line
# and holds R3 at its new place; after the kill and Recover › Restore demo.kicad_sch holds the same text as the copy
# (the wire pieces the drag added get their uuids per writing, so uuids are masked for this comparison), the file it
# replaced is kept unchanged as the backup (= the sheet as it was before the edit), no recovery copy is left and the
# child sheet keeps its bytes
uq94c = json.load(open(os.path.join(sys.argv[6], "ui_script_autosave_kicad.json")))
uq94r = json.load(open(os.path.join(sys.argv[6], "ui_script_autosave_kicad_recover.json")))
_q94cdir = os.path.join(sys.argv[6], "sample_kicad_copy")
def _q94c(*n):
    try:
        return open(os.path.join(_q94cdir, *n), "rb").read().replace(b"\r", b"")
    except OSError:
        return b""
_q94ccopy = _q94c("copy.kicad_sch").decode("utf-8")
_q94cu = lambda t: __import__("re").sub(r"\(uuid [0-9a-f-]+\)", "(uuid U)", t)
kicad_copied = [_q94ccopy.startswith("(kicad_sch (version 20230121) (generator eeschema)"), '(symbol (lib_id "syn:R") (at 127 72.39 0) (unit 1)' in _q94ccopy, '(symbol (lib_id "syn:R") (at 114.3 72.39 0) (unit 1)' not in _q94ccopy, _q94ccopy.count('(symbol (lib_id "syn:R")') == 3, _q94cu(_q94c("demo.kicad_sch").decode("utf-8")) == _q94cu(_q94ccopy), hashlib.sha256(_q94c(".tracetium-recovery", "demo.kicad_sch.before-restore")).hexdigest() == "0c17bdc99e6f479818be71b48895d2be9962fda09c7ec19c4c489de31cd8e707", not os.path.exists(os.path.join(_q94cdir, ".tracetium-recovery", "demo.kicad_sch")), hashlib.sha256(_q94c("load.kicad_sch")).hexdigest() == "7eb57632dba0cbd1a4aeacc9011840a8a540a088b350cc1563c19141bb115a47"]
q094c_ok = all(u.get("ok") is True and u.get("steps_done") == u.get("steps_total") for u in (uq94c, uq94r)) and kicad_copied == [True] * 8
sheets_ok = sheets_ok and q094c_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and q094c_ok")
print("Q-094 autosave_kicad", uq94c.get("ok"), f'{uq94c.get("steps_done")}/{uq94c.get("steps_total")}', "recover", uq94r.get("ok"), f'{uq94r.get("steps_done")}/{uq94r.get("steps_total")}', "copy, restored sheet, backup", kicad_copied, file=sys.stderr)
# QUEUE Q-094 phase 4 (kicad_open, a small KiCad project in its own folder): the project file opens by path with its
# root sheet, the rows of its two library tables and its rule file in the Projects panel; a sheet without a project
# file opens alone; a board of format 20171130 says which release wrote it; Recent Projects lists what was opened.
# solo.kicad_sch has the other program's lock file beside it: the script sees the notice and a refused Ctrl+S.
# Opening writes nothing and neither does the refused save: every fixture file (the lock file too) keeps its bytes
# (SHA-256 of the text without carriage returns) and no file with a KiCad name was added to the folder
uq94o = json.load(open(os.path.join(sys.argv[6], "ui_script_kicad_open.json")))
_q94owant = {"fp-lib-table": "8aba4a1b92518013c350034050c1d6ec5fa29dcab9b4a59207488d7ad67c6b2e", "old.kicad_pcb": "5ee733e14a4d2a4f0d515041c41d02b2ba71d6202178077cbac0886c9c7f0cab", "open.kicad_dru": "fa327833932a6ff8eeec5b0500e818d96d90bf9c63f716645d2171402cffa726", "open.kicad_pro": "b10880daad4c6bd0b488d3ae917cab3cb97c6fd1875516c89176046bfd4ef345", "open.kicad_sch": "4daa72f0135b04f049fb9553375a652840de928f8b4a7497abac480c73fd527f", "parts.kicad_sym": "4db5a10b54fc8ddd3f23e03bc18026da4eb9b777fab1ee28fc6bc6d009c8f97d", "solo.kicad_sch": "e9ad1f0314d62cb5c3992427757934e611d4c3b820f4a02018fb6fe97d9e345d", "sym-lib-table": "cbe1e8e9cf7fdb6eed04b3dfb6070bf2bb4c510ba919a79373acb7f9977707f7", "~solo.kicad_sch.lck": "42c6308a73de44dae5106ed70a76b8620e42351d8b3e96ece7798c6becf10668"}
_q94odir = os.path.join(sys.argv[6], "sample_kicad_open")
kicad_open_untouched = [hashlib.sha256(open(os.path.join(_q94odir, n), "rb").read().replace(b"\r", b"")).hexdigest() == h for n, h in sorted(_q94owant.items())]
kicad_open_files = sorted(n for n in os.listdir(_q94odir) if "kicad" in n.lower() or "lib-table" in n.lower())
q094o_ok = uq94o.get("ok") is True and uq94o.get("steps_done") == uq94o.get("steps_total") and kicad_open_untouched == [True] * 9 and kicad_open_files == sorted(_q94owant)
sheets_ok = sheets_ok and q094o_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and q094o_ok")
print("Q-094 kicad_open", uq94o.get("ok"), f'{uq94o.get("steps_done")}/{uq94o.get("steps_total")}', "files untouched", kicad_open_untouched, kicad_open_files, file=sys.stderr)
# QUEUE Q-094 phase 8 (kicad_rules, a KiCad project with a board in its own folder): Design › Rules… lists the rules
# made from the project file's net classes and board constraints; a new rule is not applied (the project file has no
# place for it); the clearance and the track width of class pwr set to 0.7 mm are written by File › Save into the
# project file as two value spans. The board file keeps its bytes and the project file is the original with exactly
# those two numbers changed (SHA-256 of the text without carriage returns; the saved project file was given to the
# other program's command-line check as a black box – its result is in crates/tr-io-kicad/tests/it/rules_write.rs);
# no file with a KiCad name was added to the folder
uq94u = json.load(open(os.path.join(sys.argv[6], "ui_script_kicad_rules.json")))
_q94uwant = {"demo.kicad_pcb": "28c53cf7f2f43a76ab49549c9e053c467e44c5662e52720e254827e12f55eddb", "demo.kicad_pro": "32ca5579d074c3ea0aef4652785f4ab81c1b14471052e63bb01b9adbc20413f9"}
_q94udir = os.path.join(sys.argv[6], "sample_kicad_rules")
kicad_rules_untouched = [hashlib.sha256(open(os.path.join(_q94udir, n), "rb").read().replace(b"\r", b"")).hexdigest() == h for n, h in sorted(_q94uwant.items())]
kicad_rules_files = sorted(n for n in os.listdir(_q94udir) if "kicad" in n.lower())
q094u_ok = uq94u.get("ok") is True and uq94u.get("steps_done") == uq94u.get("steps_total") and kicad_rules_untouched == [True] * 2 and kicad_rules_files == sorted(_q94uwant)
sheets_ok = sheets_ok and q094u_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and q094u_ok")
print("Q-094 kicad_rules", uq94u.get("ok"), f'{uq94u.get("steps_done")}/{uq94u.get("steps_total")}', "files as expected", kicad_rules_untouched, kicad_rules_files, file=sys.stderr)
# QUEUE Q-044: ecosync – Design › Update PCB Document through the Engineering Change Order window; the saved board has
# R2 (footprint R0603 of Sample.PcbLib, a new Components6 record) linked to the part placed on Child.SchDoc next to
# the sample's own R1 (two different unique ids under the sheet symbol's), and the saved sheet has the second RES
uq44 = json.load(open(os.path.join(sys.argv[6], "ui_script_ecosync.json")))
_e44 = open(os.path.join(sys.argv[6], "sample_ecosync", "Demo.PcbDoc"), "rb").read()
_e44s = open(os.path.join(sys.argv[6], "sample_ecosync", "Child.SchDoc"), "rb").read()
ecosync_saved = [_e44.count(b"|SOURCEDESIGNATOR=R2|") == 1, len(set(_re.findall(rb"\|SOURCEUNIQUEID=\\CHILDSHT\\([A-Z]{8})\|", _e44))) == 2,
                 _e44.count(b"|SOURCEFOOTPRINTLIBRARY=Sample.PcbLib|") == 1, _e44.count(b"|PATTERN=R0603|") == 2,
                 _e44s.count(b"|LibReference=RES|") == 2 and b"|Text=R2|" in _e44s]
q044_ok = ecosync_saved == [True] * 5 and uq44.get("ok") is True and uq44.get("steps_done") == uq44.get("steps_total")
sheets_ok = sheets_ok and q044_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and q044_ok")
print("Q-044 ecosync", ecosync_saved, file=sys.stderr)
# econetnames - Update PCB with SIG taking the name GND gives up: the saved board has VSS and GND once each, no SIG
uenn = json.load(open(os.path.join(sys.argv[6], "ui_script_econetnames.json")))
_enn = open(os.path.join(sys.argv[6], "sample_econetnames", "Demo.PcbDoc"), "rb").read()
econetnames_saved = [len(_re.findall(rb"\|NAME=%s(?=[|\x00])" % n, _enn)) == k for n, k in ((b"VSS", 1), (b"GND", 1), (b"SIG", 0))]
econetnames_ok = econetnames_saved == [True] * 3 and uenn.get("ok") is True and uenn.get("steps_done") == uenn.get("steps_total")
sheets_ok = sheets_ok and econetnames_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and econetnames_ok")
print("econetnames", econetnames_saved, file=sys.stderr)
# QUEUE Q-211: ecolong – the ecosync sequence in a project folder with a long name; Report Changes… wrote the report
# (its long path in the window's info line) and Close still closed the window: every step done, the report exists and
# the saved board has R2 as in ecosync
uq211 = json.load(open(os.path.join(sys.argv[6], "ui_script_ecolong.json")))
_e211 = os.path.join(sys.argv[6], "sample_ecolong_long-project-folder-long-project-folder-long-project-folder-long-project-folder-long-project-folder-")
ecolong_saved = [os.path.isfile(os.path.join(_e211, "Project Outputs for Demo", "Change Order Report - Demo.html")),
                 open(os.path.join(_e211, "Demo.PcbDoc"), "rb").read().count(b"|SOURCEDESIGNATOR=R2|") == 1]
q211_ok = ecolong_saved == [True] * 2 and uq211.get("ok") is True and uq211.get("steps_done") == uq211.get("steps_total")
sheets_ok = sheets_ok and q211_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and q211_ok")
print("Q-211 ecolong", ecolong_saved, f'{uq211.get("steps_done")}/{uq211.get("steps_total")}', file=sys.stderr)
# QUEUE Q-212: draftclose – Properties values typed but not confirmed: Ctrl+S saved Comment 47k, Ctrl+F4 › Save saved
# Designator R9, the refused half-typed Location X left X at 3000 mil (Location.X=300), and the half-typed 33k of the
# cancelled File › Exit was not saved (the scripted run ends without the question)
uq212 = json.load(open(os.path.join(sys.argv[6], "ui_script_draftclose.json")))
_dc = [m.group().decode("latin-1") + "|" for m in _re.finditer(rb"\|RECORD=(?:1|34|41)\|[^\x00]*", open(os.path.join(sys.argv[6], "sample_draftclose", "Child.SchDoc"), "rb").read())]
draft_saved = [any("|Name=Comment|" in x and "|Text=47k|" in x for x in _dc if x.startswith("|RECORD=41|")),
               any("|Text=R9|" in x for x in _dc if x.startswith("|RECORD=34|")),
               any("|Location.X=300|" in x for x in _dc if x.startswith("|RECORD=1|")),
               not any("|Text=33k|" in x for x in _dc)]
q212_ok = draft_saved == [True] * 4 and uq212.get("ok") is True and uq212.get("steps_done") == uq212.get("steps_total")
sheets_ok = sheets_ok and q212_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and q212_ok")
print("Q-212 draftclose", draft_saved, f'{uq212.get("steps_done")}/{uq212.get("steps_total")}', file=sys.stderr)
# QUEUE Q-341: schclip – reset on, R1 copied With Reference (handle = its origin), Ctrl+V at (4500, 1000) mil, Undo /
# Redo, Save, Close Project, reopen: one component more than the fresh sample, one R1 (still at 300/300), one R?, the
# copy at 450/100 with a fresh UniqueID
uq341 = json.load(open(os.path.join(sys.argv[6], "ui_script_schclip.json")))
_rr = lambda d: [m.group().decode("latin-1") + "|" for m in _re.finditer(rb"\|RECORD=(?:1|34)\|[^\x00]*", open(os.path.join(sys.argv[6], d, "Child.SchDoc"), "rb").read())]
_sc, _sf = _rr("sample_schclip"), _rr("sample_fresh")
_cm = lambda rs: [x for x in rs if x.startswith("|RECORD=1|")]
_uid = lambda x: (_re.search(r"\|UniqueID=([^|]*)\|", x) or [None, None])[1]
_new = [x for x in _cm(_sc) if "|Location.X=450|" in x and "|Location.Y=100|" in x]
clip_saved = [len(_cm(_sc)) == len(_cm(_sf)) + 1,
              sum("|Text=R1|" in x for x in _sc if x.startswith("|RECORD=34|")) == 1,
              sum("|Text=R?|" in x for x in _sc if x.startswith("|RECORD=34|")) == 1,
              any("|Location.X=300|" in x and "|Location.Y=300|" in x for x in _cm(_sc)),
              len(_new) == 1 and bool(_uid(_new[0])) and _uid(_new[0]) not in {_uid(x) for x in _cm(_sf)}]
q341_ok = clip_saved == [True] * 5 and uq341.get("ok") is True and uq341.get("steps_done") == uq341.get("steps_total")
sheets_ok = sheets_ok and q341_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and q341_ok")
print("Q-341 schclip", clip_saved, f'{uq341.get("steps_done")}/{uq341.get("steps_total")}', file=sys.stderr)
# QUEUE Q-342: pinplace – Place › Pin with Designator Increment 2, Name D7, Name Increment -1, X, Alt axis, Ctrl+S: the
# saved Sample.SchLib holds each new pin once (Name and Designator as length-prefixed strings, like pin_ok)
uq342 = json.load(open(os.path.join(sys.argv[6], "ui_script_pinplace.json")))
_pp = open(os.path.join(sys.argv[6], "sample_pinplace", "Sample.SchLib"), "rb").read()
pinplace_saved = [_pp.count(b"\x02D7\x013"), _pp.count(b"\x02D6\x015"), _pp.count(b"\x02D5\x017")]
q342_ok = pinplace_saved == [1, 1, 1] and uq342.get("ok") is True and uq342.get("steps_done") == uq342.get("steps_total")
sheets_ok = sheets_ok and q342_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and q342_ok")
print("Q-342 pinplace", pinplace_saved, f'{uq342.get("steps_done")}/{uq342.get("steps_total")}', file=sys.stderr)
# QUEUE Q-343: recentdocs – Child.SchDoc closed and reopened from File › Recent Documents, then removed in File › All
# Recent Documents and Projects…: recentdocs_cfg/recent_documents.txt exists without Child.SchDoc, recent_projects.txt
# still names Demo.PrjPcb first
uq343 = json.load(open(os.path.join(sys.argv[6], "ui_script_recentdocs.json")))
_rdp = os.path.join(sys.argv[6], "recentdocs_cfg")
_rdl = open(os.path.join(_rdp, "recent_documents.txt"), encoding="utf-8", errors="replace").read().splitlines() if os.path.isfile(os.path.join(_rdp, "recent_documents.txt")) else None
_rpl = open(os.path.join(_rdp, "recent_projects.txt"), encoding="utf-8", errors="replace").read().splitlines() if os.path.isfile(os.path.join(_rdp, "recent_projects.txt")) else []
_rd0 = [_rdl is not None and not any("Child.SchDoc" in l for l in _rdl), bool(_rpl) and _rpl[0].strip().endswith("Demo.PrjPcb")]
q343_ok = _rd0 == [True, True] and uq343.get("ok") is True and uq343.get("steps_done") == uq343.get("steps_total")
sheets_ok = sheets_ok and q343_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and q343_ok")
print("Q-343 recentdocs", q343_ok, _rd0, f'{uq343.get("steps_done")}/{uq343.get("steps_total")}', file=sys.stderr)
# QUEUE Q-353: newtmpl – Create Templates Folder made newtmpl_docs/Tracetium/Templates, the app made the template Starter
# there (Starter.PrjPcb + Sheet1.SchDoc) and from it sample_newtmpl/Gamma/Gamma.PrjPcb ([Design], OutputPath for Gamma,
# the sheet listed) + Gamma/Sheet1.SchDoc; the Description "first board" is in no file (session only, D3 b)
uq353 = json.load(open(os.path.join(sys.argv[6], "ui_script_newtmpl.json")))
_ntg = os.path.join(sys.argv[6], "sample_newtmpl", "Gamma")
_ntp = open(os.path.join(_ntg, "Gamma.PrjPcb"), "rb").read() if os.path.isfile(os.path.join(_ntg, "Gamma.PrjPcb")) else b""
_ntt = os.path.join(sys.argv[6], "newtmpl_docs", "Tracetium", "Templates", "Starter")
_nta = b"".join(open(os.path.join(r, f), "rb").read() for d in (_ntg, _ntt) for r, _, fs in os.walk(d) for f in fs)
_nt0 = [_ntp.startswith(b"[Design]\r\n"), b"OutputPath=Project Outputs for Gamma\r\n" in _ntp, b"DocumentPath=Sheet1.SchDoc\r\n[Configuration1]\r\n" in _ntp,
        os.path.isfile(os.path.join(_ntg, "Sheet1.SchDoc")), os.path.isfile(os.path.join(_ntt, "Starter.PrjPcb")), b"first board" not in _nta]
q353_ok = _nt0 == [True] * 6 and uq353.get("ok") is True and uq353.get("steps_done") == uq353.get("steps_total")
sheets_ok = sheets_ok and q353_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and q353_ok")
print("Q-353 newtmpl", q353_ok, _nt0, f'{uq353.get("steps_done")}/{uq353.get("steps_total")}', file=sys.stderr)
# QUEUE Q-354 step 4: addnewlib – Add New to Project › Schematic Library / PCB Library saved Schlib1.SchLib (Component_1)
# and PcbLib1.PcbLib (PCBComponent_1 and the drawn TESTPOINT) beside Demo.PrjPcb, both listed in it; kicadaddnew – Add New › Schematic on the KiCad
# project wrote Sheet1.kicad_sch and the root demo.kicad_sch names it in its new sheet symbol
uq354l = json.load(open(os.path.join(sys.argv[6], "ui_script_addnewlib.json")))
uq354k = json.load(open(os.path.join(sys.argv[6], "ui_script_kicadaddnew.json")))
def _q354(*p):
    f = os.path.join(sys.argv[6], *p)
    return open(f, "rb").read() if os.path.isfile(f) else b""
def _q354has(b, name):
    return name.encode() in b or name.encode("utf-16-le") in b
_anl, _anp, _anj = _q354("sample_addnewlib", "Schlib1.SchLib"), _q354("sample_addnewlib", "PcbLib1.PcbLib"), _q354("sample_addnewlib", "Demo.PrjPcb")
_ank, _anr = _q354("sample_kicadaddnew", "Sheet1.kicad_sch"), _q354("sample_kicadaddnew", "demo.kicad_sch")
_an0 = [_q354has(_anl, "Component_1"), _q354has(_anp, "PCBComponent_1"), _q354has(_anp, "TESTPOINT"), b"DocumentPath=Schlib1.SchLib\r\n" in _anj,
        b"DocumentPath=PcbLib1.PcbLib\r\n" in _anj, _ank.startswith(b"(kicad_sch"), b'"Sheet1.kicad_sch"' in _anr]
q354_ok = _an0 == [True] * 7 and all(u.get("ok") is True and u.get("steps_done") == u.get("steps_total") for u in (uq354l, uq354k))
sheets_ok = sheets_ok and q354_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and q354_ok")
print("Q-354 addnewlib/kicadaddnew", q354_ok, _an0, f'{uq354l.get("steps_done")}/{uq354l.get("steps_total")}', f'{uq354k.get("steps_done")}/{uq354k.get("steps_total")}', file=sys.stderr)
# QUEUE Q-245: draftopen – a project dropped while a Properties value is typed but not confirmed: Save wrote Comment 47k
# into prj1, the refused half-typed Location X left X at 3000 mil (Location.X=300), the dropped project kept Comment 10k
uq245 = json.load(open(os.path.join(sys.argv[6], "ui_script_draftopen.json")))
_rd = lambda d: [m.group().decode("latin-1") + "|" for m in _re.finditer(rb"\|RECORD=(?:1|41)\|[^\x00]*", open(os.path.join(sys.argv[6], d, "Child.SchDoc"), "rb").read())]
_do, _dx = _rd("sample_draftopen"), _rd("sample_draftopen_other")
dropopen_saved = [any("|Name=Comment|" in x and "|Text=47k|" in x for x in _do if x.startswith("|RECORD=41|")),
                  any("|Location.X=300|" in x for x in _do if x.startswith("|RECORD=1|")),
                  any("|Name=Comment|" in x and "|Text=10k|" in x for x in _dx if x.startswith("|RECORD=41|")),
                  not any("|Text=47k|" in x for x in _dx)]
q245_ok = dropopen_saved == [True] * 4 and uq245.get("ok") is True and uq245.get("steps_done") == uq245.get("steps_total")
sheets_ok = sheets_ok and q245_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and q245_ok")
print("Q-245 draftopen", dropopen_saved, f'{uq245.get("steps_done")}/{uq245.get("steps_total")}', file=sys.stderr)
# QUEUE Q-325: refusedvalue – a refused half-typed Location X (12.5m) changed nothing; the valid 2500mil + Enter + Ctrl+S
# saved Location.X=250 (was 300) and nothing else of R1's location; Q-327: the same ui-script then refuses 0.2xx in the
# Width of the free board track (note + Messages line, File › Save disabled), Q-328: then ".Designator" typed into the
# on-canvas F2 edit of a new board string is refused (note next to the string + Messages line) – all its steps count in steps_done == steps_total
uq325 = json.load(open(os.path.join(sys.argv[6], "ui_script_refusedvalue.json")))
_rv = [m.group().decode("latin-1") + "|" for m in _re.finditer(rb"\|RECORD=1\|[^\x00]*", open(os.path.join(sys.argv[6], "sample_refusedvalue", "Child.SchDoc"), "rb").read())]
# Q-326: the switch through File › Recent Projects wrote nothing to the other sample – its R1 keeps Location.X=300
_rvo = [m.group().decode("latin-1") + "|" for m in _re.finditer(rb"\|RECORD=1\|[^\x00]*", open(os.path.join(sys.argv[6], "sample_refusedvalue_other", "Child.SchDoc"), "rb").read())]
# a "|" typed into the Designator is refused: the saved record still says R1
_rvd = [m.group().decode("latin-1") + "|" for m in _re.finditer(rb"\|RECORD=34\|[^\x00]*", open(os.path.join(sys.argv[6], "sample_refusedvalue", "Child.SchDoc"), "rb").read())]
refused_saved = [any("|Location.X=250|" in x for x in _rv), not any("|Location.X=300|" in x for x in _rv), any("|Location.X=300|" in x for x in _rvo), any("|Text=R1|" in x for x in _rvd)]
q325_ok = refused_saved == [True] * 4 and uq325.get("ok") is True and uq325.get("steps_done") == uq325.get("steps_total")
sheets_ok = sheets_ok and q325_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and q325_ok")
print("Q-325 refusedvalue", refused_saved, f'{uq325.get("steps_done")}/{uq325.get("steps_total")}', file=sys.stderr)
# QUEUE Q-410: parammgr – Tools › Parameter Manager… wrote ONE new parameter (Accuracy = 5%, hidden, no lock) into the
# sheet that had no tab; the removed column left nothing, the Comment is as it was
uq410 = json.load(open(os.path.join(sys.argv[6], "ui_script_parammgr.json")))
_pm = [m.group().decode("latin-1") + "|" for m in _re.finditer(rb"\|RECORD=41\|[^\x00]*", open(os.path.join(sys.argv[6], "sample_parammgr", "Child.SchDoc"), "rb").read())]
_pma = [x for x in _pm if "|Name=Accuracy|" in x]
parammgr_saved = [len(_pma) == 1, all("|Text=5%|" in x and "|IsHidden=T|" in x and "|ReadOnlyState=" not in x for x in _pma),
                  not any("|Name=Tolerance|" in x or "|Name=Draft|" in x for x in _pm),
                  sum("|Name=Comment|" in x and "|Text=10k|" in x for x in _pm) == 1]
q410_ok = parammgr_saved == [True] * 4 and uq410.get("ok") is True and uq410.get("steps_done") == uq410.get("steps_total")
sheets_ok = sheets_ok and q410_ok
note_sheets("install_test.sh Q-410 q410_ok")
print("Q-410 parammgr", parammgr_saved, f'{uq410.get("steps_done")}/{uq410.get("steps_total")}', file=sys.stderr)
# footprints – Properties of three selected parts gave them one footprint, a cell of the Parameter Manager changed the
# one of R3: two models R0805 and one R0603, each still the current PCB model of its part
ufps = json.load(open(os.path.join(sys.argv[6], "ui_script_footprints.json")))
_fps = [m.group().decode("latin-1") + "|" for m in _re.finditer(rb"\|RECORD=45\|[^\x00]*", open(os.path.join(sys.argv[6], "sample_footprints", "Child.SchDoc"), "rb").read())]
footprints_saved = [len(_fps) == 3, sum("|ModelName=R0805|" in x for x in _fps) == 2, sum("|ModelName=R0603|" in x for x in _fps) == 1,
                    all("|ModelType=PCBLIB|" in x and "|IsCurrent=T|" in x for x in _fps)]
fps_ok = footprints_saved == [True] * 4 and ufps.get("ok") is True and ufps.get("steps_done") == ufps.get("steps_total")
sheets_ok = sheets_ok and fps_ok
note_sheets("install_test.sh footprints fps_ok")
print("footprints", footprints_saved, f'{ufps.get("steps_done")}/{ufps.get("steps_total")}', file=sys.stderr)
# QUEUE Q-492: libupdate – Tools › Update From Libraries… gave R1 the body and the pins of the library component; the part
# itself (place, unique ID, designator, Comment) is as it was
uq492 = json.load(open(os.path.join(sys.argv[6], "ui_script_libupdate.json")))
_lu = [m.group().decode("latin-1") + "|" for m in _re.finditer(rb"\|RECORD=\d+\|[^\x00]*", open(os.path.join(sys.argv[6], "sample_libupdate", "Child.SchDoc"), "rb").read())]
_luc = [x for x in _lu if x.startswith("|RECORD=1|")]
_lup = [x for x in _lu if x.startswith("|RECORD=2|")]
_lub = [x for x in _lu if x.startswith("|RECORD=14|")]
libupdate_saved = [len(_luc) == 1 and all(t in _luc[0] for t in ("|Location.X=300|", "|Location.Y=300|", "|UniqueID=ABCDEFGH|", "|ComponentDescription=Resistor|")),
                   sorted(x.split("|Name=")[1][:2] for x in _lup) == ["A|", "B|"] and all("|PinLength=10|" in x for x in _lup),
                   len(_lub) == 1 and "|Location.Y=296|" in _lub[0] and "|Corner.Y=304|" in _lub[0],
                   sum("|Text=R1|" in x or "|Text=10k|" in x for x in _lu) == 2]
q492_ok = libupdate_saved == [True] * 4 and uq492.get("ok") is True and uq492.get("steps_done") == uq492.get("steps_total")
sheets_ok = sheets_ok and q492_ok
note_sheets("install_test.sh Q-492 q492_ok")
print("Q-492 libupdate", libupdate_saved, f'{uq492.get("steps_done")}/{uq492.get("steps_total")}', file=sys.stderr)
# QUEUE Q-340 step 2: paramgrid – Parameters grid Add / Duplicate / Value ▾ / Lock / Visible / Show Parameter Name; the
# saved Child.SchDoc holds Parameter1=5% on R1 and on its copy, and ShowName=T and the lock (ReadOnlyState=3, Q-355) on exactly one; one of the two Comments is locked too
uq340 = json.load(open(os.path.join(sys.argv[6], "ui_script_paramgrid.json")))
_pg = [m.group().decode("latin-1") + "|" for m in _re.finditer(rb"\|RECORD=41\|[^\x00]*", open(os.path.join(sys.argv[6], "sample_paramgrid", "Child.SchDoc"), "rb").read())]
_pgc = [x for x in _pg if "|Name=Comment|" in x]
_pg = [x for x in _pg if "|Name=Parameter1|" in x]
paramgrid_saved = [len(_pg) == 2, all("|Text=5%|" in x for x in _pg), sum("|ShowName=T|" in x for x in _pg) == 1,
                   sum("|ReadOnlyState=3|" in x for x in _pg) == 1, sum("|ReadOnlyState=" in x for x in _pg) == 1,
                   sum("|ReadOnlyState=3|" in x for x in _pgc) == 1]
q340_ok = paramgrid_saved == [True] * 6 and uq340.get("ok") is True and uq340.get("steps_done") == uq340.get("steps_total")
sheets_ok = sheets_ok and q340_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and q340_ok")
print("Q-340 paramgrid", paramgrid_saved, f'{uq340.get("steps_done")}/{uq340.get("steps_total")}', file=sys.stderr)
# QUEUE Q-349: partprops – the placed DUAL is saved as part 2 with the lock of its designator; the lock of the sub-part was
# taken off after the reopen
uq349 = json.load(open(os.path.join(sys.argv[6], "ui_script_partprops.json")))
_pp = [m.group().decode("latin-1") + "|" for m in _re.finditer(rb"\|RECORD=1\|[^\x00]*", open(os.path.join(sys.argv[6], "sample_partprops", "Child.SchDoc"), "rb").read())]
_ppd = [x for x in _pp if "|libreference=dual|" in x.lower()]
partprops_saved = [len(_ppd) == 1, all("|currentpartid=2|" in x.lower() for x in _ppd), all("|DesignatorLocked=T|" in x for x in _ppd),
                   sum("|PartIDLocked=F|" in x for x in _ppd) == 1 and sum("|PartIDLocked=" in x for x in _pp) == 1, sum("|DesignatorLocked=" in x for x in _pp) == 1]
# the part had no footprint; Properties gave it one
partprops_saved.append(len(_re.findall(rb"(?i)\|RECORD=45\|[^\x00]*\|ModelName=SOIC14\|", open(os.path.join(sys.argv[6], "sample_partprops", "Child.SchDoc"), "rb").read())) == 1)
q349_ok = partprops_saved == [True] * 6 and uq349.get("ok") is True and uq349.get("steps_done") == uq349.get("steps_total")
sheets_ok = sheets_ok and q349_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and q349_ok")
print("Q-349 partprops", partprops_saved, f'{uq349.get("steps_done")}/{uq349.get("steps_total")}', file=sys.stderr)
# Q-250: damagedlibs - two damaged libraries and a board with an unusable rule length open and Messages names what could not be read (all patches hit once)
uq250 = json.load(open(os.path.join(sys.argv[6], "ui_script_damagedlibs.json")))
q250_ok = open(os.path.join(sys.argv[6], "patch_damagedlibs.txt")).read().split() == ["1"] * 3 and uq250.get("ok") is True and uq250.get("steps_done") == uq250.get("steps_total")
sheets_ok = sheets_ok and q250_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and q250_ok")
print("Q-250 damagedlibs", q250_ok, f'{uq250.get("steps_done")}/{uq250.get("steps_total")}', file=sys.stderr)
# Q-355: paramstate - the Comment with a value locked alone (ReadOnlyState=2) has a closed lock, unlocked it is saved with 1; a name locked alone (1) stays so while the value changes
uq355 = json.load(open(os.path.join(sys.argv[6], "ui_script_paramstate.json")))
_ps355 = [m.group().decode("latin-1") + "|" for m in _re.finditer(rb"\|RECORD=41\|[^\x00]*", open(os.path.join(sys.argv[6], "sample_paramstate", "Child.SchDoc"), "rb").read())]
paramstate_saved = [open(os.path.join(sys.argv[6], "patch_paramstate.txt")).read().split() == ["1", "1"],
                    [("|Text=22k|" in x, "|ReadOnlyState=1|" in x) for x in _ps355 if "|Name=Comment|" in x] == [(True, True)],
                    [("|Text=Width2|" in x, "|ReadOnlyState=1|" in x) for x in _ps355 if "|Name=Rule|" in x] == [(True, True)]]
q355_ok = paramstate_saved == [True] * 3 and uq355.get("ok") is True and uq355.get("steps_done") == uq355.get("steps_total")
sheets_ok = sheets_ok and q355_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and q355_ok")
print("Q-355 paramstate", paramstate_saved, f'{uq355.get("steps_done")}/{uq355.get("steps_total")}', file=sys.stderr)
# Q-355: paramlockfields - the locked net class of a directive and the locked sheet number took their new values after they were unlocked, no lock is left
uq355f = json.load(open(os.path.join(sys.argv[6], "ui_script_paramlockfields.json")))
def _pl355(doc, name):
    d = open(os.path.join(sys.argv[6], "sample_paramlockfields", doc), "rb").read()
    recs = [m.group().decode("latin-1") + "|" for m in _re.finditer(rb"\|RECORD=41\|[^\x00]*", d)]
    return [x for x in recs if "|Name=" + name + "|" in x]
paramlock_saved = [open(os.path.join(sys.argv[6], "patch_paramlockfields.txt")).read().split() == ["1", "1"],
                   [("|Text=Clocks|" in x, "|ReadOnlyState=" in x) for x in _pl355("Child.SchDoc", "ClassName")] == [(True, False)],
                   [("|Text=1|" in x, "|ReadOnlyState=" in x) for x in _pl355("Top.SchDoc", "SheetNumber")] == [(True, False)],
                   ["|Text=2|" in x for x in _pl355("Child.SchDoc", "SheetNumber")] == [True]]
q355f_ok = paramlock_saved == [True] * 4 and uq355f.get("ok") is True and uq355f.get("steps_done") == uq355f.get("steps_total")
sheets_ok = sheets_ok and q355f_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and q355f_ok")
print("Q-355 paramlockfields", paramlock_saved, f'{uq355f.get("steps_done")}/{uq355f.get("steps_total")}', file=sys.stderr)
# Q-212: --text-bench measured 60 frames of the most text-heavy sample sheet, the report names no file
try:
    tb = json.load(open(os.path.join(sys.argv[6], "text_bench.json")))
except Exception as e:
    tb = {"ok": False, "error": str(e)}
text_bench_ok = (tb.get("ok") is True and tb.get("frames") == 60 and tb.get("ms_p95", 0) > 0 and tb.get("texts", 0) > 0
                 and str(tb.get("sheet", "")).startswith("sheet 1 of ") and ".SchDoc" not in json.dumps(tb))
sheets_ok = sheets_ok and text_bench_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and text_bench_ok")
print("Q-212 text bench", text_bench_ok, tb, file=sys.stderr)
# Q-237: --mcad-snapshot wrote the board of the sample: exit 0, the stdout line, one board at the origin with an outline
# and parts, every STEP file the JSON names is there
def _q237():
    d = sys.argv[6]
    v = json.load(open(os.path.join(d, "mcad.json"), encoding="utf-8"))
    names = v.get("files", {})
    b = v["boards"][0]
    step = lambda n: open(os.path.join(d, "mcad_step", n), "rb").read(13) == b"ISO-10303-21;"
    return [open(os.path.join(d, "mcad.rc")).read().strip() == "0",
            open(os.path.join(d, "mcad.log"), encoding="utf-8").read().startswith(f"mcad-snapshot: Demo \u2013 1 board, {len(b['parts'])} parts,"),
            len(v["boards"]) == 1 and len(b["parts"]) > 0 and len(b["board_spec"]["outline"]["segments"]) >= 4,
            b["transform_4x4"] == [[1, 0, 0, 0], [0, 1, 0, 0], [0, 0, 1, 0], [0, 0, 0, 1]],
            "board:" + b["board_id"] in names and all(step(n) for n in names.values())]
try:
    q237_checks = _q237()
except Exception as e:
    q237_checks = [False, str(e)]
q237_ok = q237_checks == [True] * 5
sheets_ok = sheets_ok and q237_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and q237_ok")
print("Q-237 mcad snapshot", q237_ok, q237_checks, file=sys.stderr)
# Q-225 (D-111): --export-design wrote the sample's design facts and the PNG tiles of both sheets: exit 0, the stdout
# line with the counts, R1 (footprint, pins, not fitted in "Without R1"), GND with R1-1, both sheets with 150 dpi tiles
# whose PNG files exist with the listed pixel size, nothing left unexported, no load error, no absolute path of the PC
def _q225():
    ed = os.path.join(sys.argv[6], "export_design")
    rc = open(os.path.join(sys.argv[6], "export_design.rc")).read().strip()
    log = open(os.path.join(sys.argv[6], "export_design.log"), encoding="utf-8", errors="replace").read()
    raw = open(os.path.join(ed, "design.json"), encoding="utf-8").read()
    d = json.loads(raw)
    r1 = [p for p in d.get("parts", []) if p.get("designator") == "R1"]
    gnd = [n for n in d.get("nets", []) if n.get("name") == "GND"]
    sheets = d.get("sheets", [])
    tiles, tiles_ok = 0, len(sheets) == 2
    for sh in sheets:
        ts = sh.get("tiles") or []
        tiles_ok = tiles_ok and sh.get("tile_dpi") == 150.0 and len(ts) > 0
        for t in ts:
            tiles += 1
            f = os.path.join(ed, *str(t.get("file", "")).split("/"))
            b = open(f, "rb").read(24) if os.path.isfile(f) else b""
            tiles_ok = tiles_ok and b[:8] == b"\x89PNG\r\n\x1a\n" and (int.from_bytes(b[16:20], "big"), int.from_bytes(b[20:24], "big")) == (t.get("width_px"), t.get("height_px"))
    md = open(os.path.join(ed, "design.md"), encoding="utf-8").read()
    checks = [rc == "0", log.startswith(f"export-design: Demo \u2013 {len(d.get('parts', []))} parts,") and f"{tiles} sheet tiles" in log,
              d.get("format") == "tracetium-design-export" and d.get("format_version") == 1,
              len(r1) == 1 and r1[0].get("footprint") == "R0603" and len(r1[0].get("pins", [])) == 2 and r1[0].get("not_fitted_in") == ["Without R1"],
              len(gnd) == 1 and "R1-1" in gnd[0].get("pins", []),
              [sh.get("document") for sh in sheets] == ["Top.SchDoc", "Child.SchDoc"], tiles_ok,
              d.get("not_exported_yet") == [] and d.get("load_errors") == [],
              md.startswith("# Design export: Demo\n") and "(sheets/01-" in md,
              os.path.abspath(sys.argv[6]) not in raw]
    return checks, tiles
try:
    q225_checks, q225_tiles = _q225()
except Exception as e:
    q225_checks, q225_tiles = [False, str(e)], 0
q225_ok = q225_checks == [True] * 10
sheets_ok = sheets_ok and q225_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and q225_ok")
print("Q-225 export design", q225_ok, q225_checks, f"tiles={q225_tiles}", file=sys.stderr)
# QUEUE Q-054: ecoclasses – classes and a differential pair from the sheet to the board. The saved board has the net
# class Signals with the three nets (a new Classes6 record of KIND 0), the differential pair D on D_P / D_N beside
# the board's own pair DP, its class Fast (KIND 6) and the sheet's component class Child with the two new parts; the
# saved sheet has the three directives with their parameters
uq54 = json.load(open(os.path.join(sys.argv[6], "ui_script_ecoclasses.json")))
_e54d = os.path.join(sys.argv[6], "sample_ecoclasses", "Demo.PcbDoc")
_e54c, _e54p = _cfb_stream(_e54d, "Classes6/Data"), _cfb_stream(_e54d, "DifferentialPairs6/Data")
_e54s = _cfb_stream(os.path.join(sys.argv[6], "sample_ecoclasses", "Child.SchDoc"), "FileHeader")
ecoclasses_saved = [_e54c.count(b"|NAME=Signals|KIND=0|SUPERCLASS=FALSE|M0=D_N|M1=D_P|M2=SIG|") == 1, _e54c.count(b"|NAME=Fast|KIND=6|SUPERCLASS=FALSE|M0=D|") == 1,
                    _e54c.count(b"|NAME=Child|KIND=1|SUPERCLASS=FALSE|M0=R1|M1=R2|M2=R3|") == 1,
                    _e54p.count(b"|NAME=D|POSITIVENETNAME=D_P|NEGATIVENETNAME=D_N") == 1 and _e54p.count(b"|NAME=DP|POSITIVENETNAME=DP_P|NEGATIVENETNAME=DP_N") == 1,
                    _e54s.count(b"|Text=Signals|Name=ClassName|") == 3, _e54s.count(b"|Text=True|Name=DifferentialPair|") == 2 and _e54s.count(b"|Text=Fast|Name=DifferentialPairClassName|") == 2]
q054_ok = ecoclasses_saved == [True] * 6 and uq54.get("ok") is True and uq54.get("steps_done") == uq54.get("steps_total")
sheets_ok = sheets_ok and q054_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and q054_ok")
print("Q-054 ecoclasses", ecoclasses_saved, file=sys.stderr)
# QUEUE Q-054 phase 6: ecoparams – the parameters of a part on its board component. The saved board has ONE group
# of R1's own parameters with the one parameter left (Tolerance = 5%; Rating came and went), the saved sheet has the
# parameter with that value
uq54p = json.load(open(os.path.join(sys.argv[6], "ui_script_ecoparams.json")))
_e54pd = os.path.join(sys.argv[6], "sample_ecoparams", "Demo.PcbDoc")
_e54pp = _cfb_stream(_e54pd, "PrimitiveParameters/Data")
_e54ps = _cfb_stream(os.path.join(sys.argv[6], "sample_ecoparams", "Child.SchDoc"), "FileHeader")
ecoparams_saved = [_e54pp.count(b"|ID=Component#0|VARIANTGUID=|COUNT=1") == 1, _e54pp.count(b"|NAME=Tolerance|VALUE=5%|ISIMPORTED=TRUE") == 1, b"Rating" not in _e54pp and _e54pp.count(b"|NAME=") == 1,
                   _cfb_stream(_e54pd, "PrimitiveParameters/Header") == (1).to_bytes(4, "little"), _e54ps.count(b"|Text=5%|Name=Tolerance|") == 1 and b"Name=Rating" not in _e54ps]
q054p_ok = ecoparams_saved == [True] * 5 and uq54p.get("ok") is True and uq54p.get("steps_done") == uq54p.get("steps_total")
sheets_ok = sheets_ok and q054p_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and q054p_ok")
print("Q-054 ecoparams", ecoparams_saved, file=sys.stderr)
# QUEUE Q-117: ecoparamsback – the board's parameter list goes back to the sheet. The saved sheet has Tolerance with
# the board's value 1% and no Rating; the saved board still has ONE parameter, Tolerance = 1%
uq117 = json.load(open(os.path.join(sys.argv[6], "ui_script_ecoparamsback.json")))
_q117d = os.path.join(sys.argv[6], "sample_ecoparamsback", "Demo.PcbDoc")
_q117p = _cfb_stream(_q117d, "PrimitiveParameters/Data")
_q117s = _cfb_stream(os.path.join(sys.argv[6], "sample_ecoparamsback", "Child.SchDoc"), "FileHeader")
ecoparamsback_saved = [_q117s.count(b"|Text=1%|Name=Tolerance|") == 1, b"Name=Rating" not in _q117s and b"Text=5%" not in _q117s,
                       _q117p.count(b"|NAME=Tolerance|VALUE=1%|ISIMPORTED=TRUE") == 1 and _q117p.count(b"|NAME=") == 1]
q117_ok = ecoparamsback_saved == [True] * 3 and uq117.get("ok") is True and uq117.get("steps_done") == uq117.get("steps_total")
sheets_ok = sheets_ok and q117_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and q117_ok")
print("Q-117 ecoparamsback", ecoparamsback_saved, file=sys.stderr)
# QUEUE Q-054 phase 7: classgen – Project › Project Options. The saved project file has the sheet's component class
# switched on again (the key written into its document section), the project's own pair suffix after the parameter
# section and nothing else new
uq54g = json.load(open(os.path.join(sys.argv[6], "ui_script_classgen.json")))
_e54g = open(os.path.join(sys.argv[6], "sample_classgen", "Demo.PrjPcb"), "rb").read()
classgen_saved = [_e54g.count(b"DocumentPath=Child.SchDoc\r\nClassGenCCAutoEnabled=1\r\n") == 1, _e54g.count(b"ClassGenCCAutoEnabled=") == 1,
                  _e54g.count(b"Value=B\r\n[DiffPairSuffix1]\r\nPositive=_H\r\nNegative=_L\r\n[") == 1, b"[PrjClassGen]" not in _e54g]
q054g_ok = classgen_saved == [True] * 4 and uq54g.get("ok") is True and uq54g.get("steps_done") == uq54g.get("steps_total")
sheets_ok = sheets_ok and q054g_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and q054g_ok")
print("Q-054 classgen", classgen_saved, file=sys.stderr)
# QUEUE Q-173: ecorooms – Generate Rooms of Child.SchDoc. The saved project file has the key in the sheet's section,
# the saved board ONE room record as RefEDA writes it after Update PCB (N-056: name = class, InComponentClass scope,
# priority 1, the 2000 x 1000 mil rectangle at the origin, last vertex = first)
uq173 = json.load(open(os.path.join(sys.argv[6], "ui_script_ecorooms.json")))
_q173d = os.path.join(sys.argv[6], "sample_ecorooms", "Demo.PcbDoc")
_q173r = _cfb_stream(_q173d, "Rules6/Data")
_q173p = open(os.path.join(sys.argv[6], "sample_ecorooms", "Demo.PrjPcb"), "rb").read()
ecorooms_saved = [_q173p.count(b"DocumentPath=Child.SchDoc\r\nClassGenCCAutoRoomEnabled=1\r\n") == 1,
                  _q173r.count(b"|RULEKIND=RoomDefinition|NETSCOPE=AnyNet|LAYERKIND=SameLayer|SCOPE1EXPRESSION=InComponentClass('Child')|SCOPE2EXPRESSION=All|NAME=Child|ENABLED=TRUE|PRIORITY=1|COMMENT=|UNIQUEID=") == 1,
                  _q173r.count(b"|VX0=0mil|VY0=0mil|") == 1 and _q173r.count(b"|VX1=2000mil|VY1=0mil|") == 1 and _q173r.count(b"|VX2=2000mil|VY2=1000mil|") == 1 and _q173r.count(b"|VX3=0mil|VY3=1000mil|") == 1 and _q173r.count(b"|VX4=0mil|VY4=0mil|") == 1,
                  _q173r.count(b"|CONFINEMENTSTYLE=ConfineIn|FORMATCOPY=TRUE|LOCKCOMPONENTS=FALSE") == 1]
q173_ok = ecorooms_saved == [True] * 4 and uq173.get("ok") is True and uq173.get("steps_done") == uq173.get("steps_total")
sheets_ok = sheets_ok and q173_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and q173_ok")
print("Q-173 ecorooms", ecorooms_saved, file=sys.stderr)
# QUEUE Q-303: diffrules – rooms and rules of directives in the Differences window (both patches of Child.SchDoc hit
# once). The saved board keeps the rule the directive made (UniqueID RUL, scope SIG, priority 1; max width changed in
# Design › Rules…) and the room, although the directive is gone from the saved sheet: neither is ever removed
uq303 = json.load(open(os.path.join(sys.argv[6], "ui_script_diffrules.json")))
_q303r = _cfb_stream(os.path.join(sys.argv[6], "sample_diffrules", "Demo.PcbDoc"), "Rules6/Data")
_q303s = open(os.path.join(sys.argv[6], "sample_diffrules", "Child.SchDoc"), "rb").read()
_q303h = os.path.join(sys.argv[6], "patch_diffrules.txt")
diffrules_saved = [os.path.isfile(_q303h) and open(_q303h).read().strip() == "1 1",
                   _q303r.count(b"|SCOPE1EXPRESSION=InNet('SIG')|SCOPE2EXPRESSION=All|NAME=W|ENABLED=TRUE|PRIORITY=1|COMMENT=|UNIQUEID=RUL|DEFINEDBYLOGICALDOCUMENT=TRUE|MAXLIMIT=27.5591mil|") == 1,
                   _q303r.count(b"|RULEKIND=RoomDefinition|") == 1, b"UniqueID=RUL|" not in _q303s]
q303_ok = diffrules_saved == [True] * 4 and uq303.get("ok") is True and uq303.get("steps_done") == uq303.get("steps_total")
sheets_ok = sheets_ok and q303_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and q303_ok")
print("Q-303 diffrules", diffrules_saved, f'{uq303.get("steps_done")}/{uq303.get("steps_total")}', file=sys.stderr)
# QUEUE Q-117: compnets – Generate Net Classes for Components. The saved project file has the option on (a new
# [PrjClassGen] section – the sample has none), the saved board a net class R1_Nets with the two nets of R1's pins
uq117c = json.load(open(os.path.join(sys.argv[6], "ui_script_compnets.json")))
_q117cp = open(os.path.join(sys.argv[6], "sample_compnets", "Demo.PrjPcb"), "rb").read()
_q117cc = _cfb_stream(os.path.join(sys.argv[6], "sample_compnets", "Demo.PcbDoc"), "Classes6/Data")
compnets_saved = [_q117cp.count(b"[PrjClassGen]\r\nNetClassAutoCompEnabled=1\r\n") == 1,
                  _q117cc.count(b"|NAME=R1_Nets|KIND=0|SUPERCLASS=FALSE|M0=GND|M1=SIG|") == 1]
q117c_ok = compnets_saved == [True] * 2 and uq117c.get("ok") is True and uq117c.get("steps_done") == uq117c.get("steps_total")
sheets_ok = sheets_ok and q117c_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and q117c_ok")
print("Q-117 compnets", compnets_saved, file=sys.stderr)
# QUEUE Q-487: netclassopts – the project file has the options for bus sections and named signal harnesses on
uq487 = json.load(open(os.path.join(sys.argv[6], "ui_script_netclassopts.json")))
_q487p = open(os.path.join(sys.argv[6], "sample_netclassopts", "Demo.PrjPcb"), "rb").read()
netclassopts_ok = _q487p.count(b"[PrjClassGen]\r\nNetClassSeparateForBusSections=1\r\nNetClassAutoNamedHarnessEnabled=1\r\n") == 1 and uq487.get("ok") is True and uq487.get("steps_done") == uq487.get("steps_total")
sheets_ok = sheets_ok and netclassopts_ok
note_sheets("install_test.sh Q-487 netclassopts_ok")
print("Q-487 netclassopts", netclassopts_ok, uq487.get("steps_done"), "/", uq487.get("steps_total"), file=sys.stderr)
# QUEUE Q-171: q171dir – the directive placed from the Active Bar was mirrored / turned on the cursor and saved
# (Child.SchDoc: the sample's directive plus one named Parameter Set with Orientation=1); the project file holds
# Generate Net Classes for Buses back on after Set To Installation Defaults (one key, value 1)
uq171 = json.load(open(os.path.join(sys.argv[6], "ui_script_q171dir.json")))
_q171s = _cfb_stream(os.path.join(sys.argv[6], "sample_q171dir", "Child.SchDoc"), "FileHeader")
_q171r = [r for r in _q171s.split(b"|RECORD=")[1:] if r.startswith(b"43|")]
_q171p = open(os.path.join(sys.argv[6], "sample_q171dir", "Demo.PrjPcb"), "rb").read()
q171dir_saved = [len(_q171r) == 2, sum(1 for r in _q171r if b"|Name=Parameter Set" in r and b"|Orientation=1" in r) == 1,
                 _q171p.count(b"NetClassAutoBusEnabled=1\r\n") == 1 and b"NetClassAutoBusEnabled=0" not in _q171p]
q171_ok = q171dir_saved == [True] * 3 and uq171.get("ok") is True and uq171.get("steps_done") == uq171.get("steps_total")
sheets_ok = sheets_ok and q171_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and q171_ok")
print("Q-171 q171dir", q171dir_saved, file=sys.stderr)
# QUEUE Q-171: q171dirm – two directives edited together in the Properties panel and saved: Child.SchDoc holds the
# sample's directive plus two new ones, two parameters ClassName = Signals and two DifferentialPair = True
uq171m2 = json.load(open(os.path.join(sys.argv[6], "ui_script_q171dirm.json")))
_q171ms = _cfb_stream(os.path.join(sys.argv[6], "sample_q171dirm", "Child.SchDoc"), "FileHeader")
_q171mr = _q171ms.split(b"|RECORD=")[1:]
q171dirm_saved = [sum(1 for r in _q171mr if r.startswith(b"43|")) == 3,
                  sum(1 for r in _q171mr if r.startswith(b"41|") and b"|Name=ClassName" in r and b"|Text=Signals" in r) == 2,
                  sum(1 for r in _q171mr if r.startswith(b"41|") and b"|Name=DifferentialPair" in r and b"|Text=True" in r) == 2]
q171m2_ok = q171dirm_saved == [True] * 3 and uq171m2.get("ok") is True and uq171m2.get("steps_done") == uq171m2.get("steps_total")
sheets_ok = sheets_ok and q171m2_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and q171m2_ok")
print("Q-171 q171dirm", q171dirm_saved, file=sys.stderr)
# QUEUE Q-171: q171cm – the Connection Matrix set in Project Options is stored: one [ERC Connection Matrix] section of
# 17 rows of 17 letters, L3 (Output Pin) with E in column 3, every other cell N (the Input Pin / Output Port pair went
# back to No Report)
uq171c = json.load(open(os.path.join(sys.argv[6], "ui_script_q171cm.json")))
_q171cp = open(os.path.join(sys.argv[6], "sample_q171cm", "Demo.PrjPcb"), "rb").read()
_q171cm = [l.split(b"=", 1) for l in _q171cp.split(b"[ERC Connection Matrix]\r\n")[-1].split(b"\r\n[")[0].split(b"\r\n") if l.startswith(b"L")]
q171cm_saved = [_q171cp.count(b"[ERC Connection Matrix]\r\n") == 1,
                [n for n, _ in _q171cm] == [b"L%d" % i for i in range(1, 18)] and all(len(r) == 17 for _, r in _q171cm),
                b"".join(r for _, r in _q171cm) == b"N" * 36 + b"E" + b"N" * 252]
q171c_ok = q171cm_saved == [True] * 3 and uq171c.get("ok") is True and uq171c.get("steps_done") == uq171c.get("steps_total")
sheets_ok = sheets_ok and q171c_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and q171c_ok")
print("Q-171 q171cm", q171cm_saved, file=sys.stderr)
# QUEUE Q-171: q171er – the Error Reporting levels set in Project Options are stored: one [Electrical Rules Check]
# section with Type10=3 (Nets with no driving source: Fatal Error) and Type1=0 (Off-grid object: No Report) and no
# other Type line (Set To Installation Defaults was left with Esc – nothing written)
uq171e = json.load(open(os.path.join(sys.argv[6], "ui_script_q171er.json")))
_q171ep = open(os.path.join(sys.argv[6], "sample_q171er", "Demo.PrjPcb"), "rb").read()
_q171es = [l for l in _q171ep.split(b"[Electrical Rules Check]\r\n")[-1].split(b"\r\n[")[0].split(b"\r\n") if l.startswith(b"Type")]
q171er_saved = [_q171ep.count(b"[Electrical Rules Check]\r\n") == 1, len(_q171es) == 2 and set(_q171es) == {b"Type1=0", b"Type10=3"}]
q171e_ok = q171er_saved == [True] * 2 and uq171e.get("ok") is True and uq171e.get("steps_done") == uq171e.get("steps_total")
sheets_ok = sheets_ok and q171e_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and q171e_ok")
print("Q-171 q171er", q171er_saved, file=sys.stderr)
# QUEUE Q-171: q171par – the project parameters set in Project Options are stored: [Parameter1] Revision = C (the
# value changed in place) and [Parameter2] Customer = Lab, no third one (Remove was undone by Refresh, then Esc)
uq171p = json.load(open(os.path.join(sys.argv[6], "ui_script_q171par.json")))
_q171pp = open(os.path.join(sys.argv[6], "sample_q171par", "Demo.PrjPcb"), "rb").read()
q171par_saved = [b"[Parameter1]\r\nName=Revision\r\nValue=C\r\n" in _q171pp,
                 b"[Parameter2]\r\nName=Customer\r\nValue=Lab\r\n" in _q171pp,
                 _q171pp.count(b"\r\n[Parameter") == 2]
q171p_ok = q171par_saved == [True] * 3 and uq171p.get("ok") is True and uq171p.get("steps_done") == uq171p.get("steps_total")
sheets_ok = sheets_ok and q171p_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and q171p_ok")
print("Q-171 q171par", q171par_saved, file=sys.stderr)
# QUEUE Q-171: q171mc – the Designator Format set in Project Options is stored once, in [Design], as
# $Component$ChannelAlpha (Set To Installation Defaults was left with Esc – nothing written)
uq171m = json.load(open(os.path.join(sys.argv[6], "ui_script_q171mc.json")))
_q171mp = open(os.path.join(sys.argv[6], "sample_q171mc", "Demo.PrjPcb"), "rb").read()
_q171md = _q171mp.split(b"[Design]\r\n", 1)[-1].split(b"\r\n[")[0]
q171mc_saved = [_q171mp.count(b"ChannelDesignatorFormatString=") == 1,
                b"ChannelDesignatorFormatString=$Component$ChannelAlpha" in _q171md.split(b"\r\n")]
q171m_ok = q171mc_saved == [True] * 2 and uq171m.get("ok") is True and uq171m.get("steps_done") == uq171m.get("steps_total")
sheets_ok = sheets_ok and q171m_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and q171m_ok")
print("Q-171 q171mc", q171mc_saved, file=sys.stderr)
# QUEUE Q-096: ecoremove – what Update PCB Document removes is saved. The saved board has two component records left
# (MH1 and R1, R1 with the pattern R0805 – the R0603 one and R2 are gone), three nets (no SIG), seven pads (the two
# of R2 gone, R1's two replaced), and the project file names the added library
uq96 = json.load(open(os.path.join(sys.argv[6], "ui_script_ecoremove.json")))
_e96d = os.path.join(sys.argv[6], "sample_ecoremove", "Demo.PcbDoc")
_e96c, _e96n = _cfb_stream(_e96d, "Components6/Data"), _cfb_stream(_e96d, "Nets6/Data")
_e96h = lambda st: int.from_bytes(_cfb_stream(_e96d, st + "/Header")[:4], "little")
ecoremove_saved = [_e96h("Components6") == 2 and _e96c.count(b"|SOURCEDESIGNATOR=") == 2, _e96c.count(b"|PATTERN=R0805") == 1 and b"|PATTERN=R0603" not in _e96c,
                   b"|SOURCEDESIGNATOR=R2|" not in _e96c and _e96c.count(b"|SOURCEDESIGNATOR=R1|") == 1, _e96h("Nets6") == 3 and b"|NAME=SIG" not in _e96n and _e96n.count(b"|NAME=") == 3,
                   _e96h("Pads6") == 7, open(os.path.join(sys.argv[6], "sample_ecoremove", "Demo.PrjPcb"), "rb").read().count(b"DocumentPath=Sample0805.PcbLib") == 1]
q096_ok = ecoremove_saved == [True] * 6 and uq96.get("ok") is True and uq96.get("steps_done") == uq96.get("steps_total")
sheets_ok = sheets_ok and q096_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and q096_ok")
print("Q-096 ecoremove", ecoremove_saved, file=sys.stderr)
# QUEUE Q-096 phase 5: ecobodies – a footprint placed from a library comes with its vias and 3D bodies. The saved
# board has R1 with the pattern R0603B (C0603M and R0603 are gone), two via records (the sample's free one, then the
# footprint's with a component index), two body records in both body streams, ONE embedded model (record with the
# sample model's id + its data stream), and the project file names the added library
uq96b = json.load(open(os.path.join(sys.argv[6], "ui_script_ecobodies.json")))
_e96bd = os.path.join(sys.argv[6], "sample_ecobodies", "Demo.PcbDoc")
_e96bc, _e96bv = _cfb_stream(_e96bd, "Components6/Data"), _cfb_stream(_e96bd, "Vias6/Data")
_e96bh = lambda st: int.from_bytes(_cfb_stream(_e96bd, st + "/Header")[:4], "little")
_e96bn = 5 + int.from_bytes(_e96bv[1:5], "little")
ecobodies_saved = [_e96bc.count(b"|PATTERN=R0603B") == 1 and b"|PATTERN=C0603M" not in _e96bc and b"|PATTERN=R0603|" not in _e96bc,
                   _e96bh("Vias6") == 2 and _e96bv[12:14] == b"\xff\xff" and len(_e96bv) > _e96bn + 14 and _e96bv[_e96bn + 12:_e96bn + 14] != b"\xff\xff",
                   _e96bh("ComponentBodies6") == 2 and _e96bh("ShapeBasedComponentBodies6") == 2,
                   _e96bh("Models") == 1 and _cfb_stream(_e96bd, "Models/Data").count(b"|ID={5A3D0A11-0000-4000-8000-53414D504C45}|") == 1,
                   len(_cfb_stream(_e96bd, "Models/0")) > 100 and len(_cfb_stream(_e96bd, "Models/1")) == 0,
                   open(os.path.join(sys.argv[6], "sample_ecobodies", "Demo.PrjPcb"), "rb").read().count(b"DocumentPath=SampleBody.PcbLib") == 1]
q096b_ok = ecobodies_saved == [True] * 6 and uq96b.get("ok") is True and uq96b.get("steps_done") == uq96b.get("steps_total")
sheets_ok = sheets_ok and q096b_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and q096b_ok")
print("Q-096 ecobodies", ecobodies_saved, file=sys.stderr)
# QUEUE Q-319: ecoturn – R1 with R0603B turned 90° and flipped to the bottom on the board, saved: R1 on the bottom
# layer, two body records with the same text in both body streams, the extruded one (MODELTYPE 0) keeps
# MODEL.3D.ROTZ=0.000 (the turn is in its vertices) and has BODYPROJECTION=1 (flipped)
uq319 = json.load(open(os.path.join(sys.argv[6], "ui_script_ecoturn.json")))
_t319d = os.path.join(sys.argv[6], "sample_ecoturn", "Demo.PcbDoc")
def _t319b(st):
    d, i, out = _cfb_stream(_t319d, st + "/Data"), 0, []
    while i + 5 <= len(d):
        n = int.from_bytes(d[i + 1:i + 5], "little"); r = d[i + 5:i + 5 + n]; i += 5 + n
        out.append(r[22:22 + int.from_bytes(r[18:22], "little")] if len(r) >= 22 else b"")
    return out
_t319p, _t319s = _t319b("ComponentBodies6"), _t319b("ShapeBasedComponentBodies6")
_t319x = [t for t in _t319p if b"|MODEL.MODELTYPE=0|" in t]
_t319c = [r for r in _cfb_stream(_t319d, "Components6/Data").split(b"\x00") if b"|PATTERN=R0603B" in r]
ecoturn_saved = [len(_t319c) == 1 and b"|LAYER=BOTTOM|" in _t319c[0], len(_t319p) == 2 and _t319p == _t319s,
                 len(_t319x) == 1 and b"|MODEL.3D.ROTZ=0.000|" in _t319x[0] and b"|BODYPROJECTION=1|" in _t319x[0]]
q319_ok = ecoturn_saved == [True] * 3 and uq319.get("ok") is True and uq319.get("steps_done") == uq319.get("steps_total")
sheets_ok = sheets_ok and q319_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and q319_ok")
print("Q-319 ecoturn", ecoturn_saved, file=sys.stderr)
# QUEUE Q-321: ecoarcs – R1 with R0603A (one older-form body with 10 mil arc corners) turned 90° and flipped, saved:
# R1 on the bottom, ONE body record in each body stream with the same text (ISSHAPEBASED=TRUE, BODYPROJECTION=1,
# MODEL.3D.ROTZ=0.000), the plain ring polygonized (24 points of 16 bytes), the shape-based twin with 8 vertices of
# 37 bytes, 4 of them arcs, plus the closing vertex
uq321 = json.load(open(os.path.join(sys.argv[6], "ui_script_ecoarcs.json")))
_a321d = os.path.join(sys.argv[6], "sample_ecoarcs", "Demo.PcbDoc")
def _a321r(st):
    d, i, out = _cfb_stream(_a321d, st + "/Data"), 0, []
    while i + 5 <= len(d):
        n = int.from_bytes(d[i + 1:i + 5], "little"); out.append(d[i + 5:i + 5 + n]); i += 5 + n
    return out
_a321p, _a321s = _a321r("ComponentBodies6"), _a321r("ShapeBasedComponentBodies6")
_a321c = [r for r in _cfb_stream(_a321d, "Components6/Data").split(b"\x00") if b"|PATTERN=R0603A" in r]
def _a321ring():
    p, t = _a321p[0], _a321s[0]
    if len(p) < 22 or len(t) < 22:
        return False
    o = 22 + int.from_bytes(p[18:22], "little")
    if p[:o] != t[:o] or len(p) < o + 4 or len(t) < o + 4:
        return False
    txt, np_, n = p[22:o], int.from_bytes(p[o:o + 4], "little"), int.from_bytes(t[o:o + 4], "little")
    return (b"|ISSHAPEBASED=TRUE|" in txt and b"|BODYPROJECTION=1|" in txt and b"|MODEL.3D.ROTZ=0.000|" in txt
            and np_ == 24 and len(p) == o + 4 + np_ * 16 and n == 8 and len(t) == o + 4 + (n + 1) * 37
            and sum(1 for k in range(n) if t[o + 4 + k * 37] == 1) == 4)
ecoarcs_saved = [len(_a321c) == 1 and b"|LAYER=BOTTOM|" in _a321c[0], len(_a321p) == 1 and len(_a321s) == 1,
                 len(_a321p) == 1 and len(_a321s) == 1 and _a321ring()]
q321_ok = ecoarcs_saved == [True] * 3 and uq321.get("ok") is True and uq321.get("steps_done") == uq321.get("steps_total")
sheets_ok = sheets_ok and q321_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and q321_ok")
# QUEUE Q-437: bodies2d – the 2D board view draws the 3D bodies; Object Visibility hides them, Draft drops the hatch
uq437 = json.load(open(os.path.join(sys.argv[6], "ui_script_bodies2d.json")))
q437_ok = uq437.get("ok") is True and uq437.get("steps_done") == uq437.get("steps_total")
sheets_ok = sheets_ok and q437_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and q437_ok")
print("Q-437 bodies2d", q437_ok, f'{uq437.get("steps_done")}/{uq437.get("steps_total")}', file=sys.stderr)
print("Q-321 ecoarcs", ecoarcs_saved, file=sys.stderr)
# QUEUE Q-116: orderpcb – File › Fabrication Outputs › Order PCB… › Save Package. The saved zip holds manifest.json
# and every file the manifest lists (same size), among them both copper layers, the outline, a drill file, the BOM
# and the pick-and-place file; the manifest says 2 copper layers, 40 x 30 mm, quantity 5 and the board document
import zipfile as _zf116
uq116 = json.load(open(os.path.join(sys.argv[6], "ui_script_orderpcb.json")))
_o116p = os.path.join(sys.argv[6], "sample_orderpcb", "Project Outputs for Demo", "Order", "Demo_Demo.zip")
_o116n, _o116m, _o116s = [], {}, {}
if os.path.isfile(_o116p):
    with _zf116.ZipFile(_o116p) as _z:
        _o116n = _z.namelist()
        _o116s = {i.filename: i.file_size for i in _z.infolist()}
        if "manifest.json" in _o116n:
            _o116m = json.loads(_z.read("manifest.json").decode("utf-8"))
_o116f = _o116m.get("files", [])
_o116q = _o116m.get("parameters", {})
orderpcb_saved = [len(_o116n) >= 12 and _o116n[-1] == "manifest.json",
                  len(_o116f) == len(_o116n) - 1 and all(_o116s.get(f.get("name")) == f.get("bytes") and len(f.get("sha256", "")) == 64 for f in _o116f),
                  all(n in _o116n for n in ("gerber/copper_l1.gbr", "gerber/copper_l2.gbr", "gerber/profile.gbr", "assembly/bom.csv", "assembly/pick_place.csv")) and any(n.endswith(".drl") for n in _o116n),
                  _o116q.get("copper_layers") == 2 and _o116q.get("board_width_mm") == 40.0 and _o116q.get("board_height_mm") == 30.0,
                  _o116m.get("schema") == 1 and _o116m.get("quantity") == 5 and _o116m.get("board") == "Demo.PcbDoc" and _o116m.get("project") == "Demo",
                  isinstance(_o116q.get("min_track_width_mm"), float) and isinstance(_o116q.get("min_hole_mm"), float) and _o116q.get("holes", 0) >= 2,
                  _o116m.get("bom_source") == "schematic"]
q116_ok = orderpcb_saved == [True] * 7 and uq116.get("ok") is True and uq116.get("steps_done") == uq116.get("steps_total")
sheets_ok = sheets_ok and q116_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and q116_ok")
print("Q-116 orderpcb", orderpcb_saved, file=sys.stderr)
# QUEUE Q-288: ordervariant – the variant Without R1 in the order package and in the Gerber files of the File menu: the
# paste file has the other pads of the board and not the two of R1, copper and mask have them, no R1 in pick-and-place
uq288 = json.load(open(os.path.join(sys.argv[6], "ui_script_ordervariant.json")))
_v288d = os.path.join(sys.argv[6], "sample_ordervariant", "Project Outputs for Demo")
_v288p = os.path.join(_v288d, "Order", "Demo_Demo.zip")
_v288z = {}
if os.path.isfile(_v288p):
    with _zf116.ZipFile(_v288p) as _z:
        _v288z = {n: _z.read(n).decode("utf-8") for n in _z.namelist()}
def _v288n(text):
    return [text.count(xy) for xy in ("X14478000Y15240000D03*", "X16002000Y15240000D03*", "X6400000Y6600000D03*")]
def _v288f(name):
    p = os.path.join(_v288d, "Gerber", name)
    return open(p, encoding="utf-8").read() if os.path.isfile(p) else ""
ordervariant_saved = [_v288n(_v288z.get("gerber/paste_top.gbr", "")) == [0, 0, 1],
                      all(_v288n(_v288z.get(f"gerber/{n}.gbr", "")) == [1, 1, 1] for n in ("copper_l1", "mask_top")),
                      "Designator" in _v288z.get("assembly/pick_place.csv", "") and "R1" not in _v288z.get("assembly/pick_place.csv", "R1"),
                      _v288n(_v288f("paste_top.gbr")) == [0, 0, 1] and _v288n(_v288f("copper_l1.gbr")) == [1, 1, 1]]
q288_ok = ordervariant_saved == [True] * 4 and uq288.get("ok") is True and uq288.get("steps_done") == uq288.get("steps_total")
sheets_ok = sheets_ok and q288_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and q288_ok")
print("Q-288 ordervariant", ordervariant_saved, file=sys.stderr)
# QUEUE Q-494: variants – Manage Variants… took Without R1 out of the project file and wrote Lite copy (R1 with the Comment
# 47k) in front of Lite (without R1); the lines before the variants and the variant with an alternate part stayed
uq494 = json.load(open(os.path.join(sys.argv[6], "ui_script_variants.json")))
_v494 = open(os.path.join(sys.argv[6], "sample_variants", "Demo.PrjPcb"), encoding="utf-8", newline="").read()
_v494o = open(os.path.join(sys.argv[6], "sample_ordervariant", "Demo.PrjPcb"), encoding="utf-8", newline="").read()
_v494h, _v494s = _v494.split("[ProjectVariant1]", 1)
_v494n = "UniqueId=ID\r\nDescription={}\r\nAllowFabrication=0\r\nParameterCount=0\r\nVariationCount=1\r\nVariation1=Designator=R1|UniqueId=\\CHILDSHT\\ABCDEFGH|Kind={}\r\n"
_v494t = _re.sub(r"UniqueId=[0-9a-f]{8}(-[0-9a-f]{4}){3}-[0-9a-f]{12}\r", "UniqueId=ID\r", _v494s)
variants_saved = [_v494h == _v494o.split("[ProjectVariant1]", 1)[0],
                  _v494t == _v494o.split("[ProjectVariant2]", 1)[1]
                  + "[ProjectVariant2]\r\n" + _v494n.format("Lite copy", "0|AlternatePart=47k")
                  + "ParamVariation1=ParameterName=Comment|VariantValue=47k\r\nParamDesignator1=R1\r\nParamVariationCount=1\r\n"
                  + "[ProjectVariant3]\r\n" + _v494n.format("Lite", "1|AlternatePart=") + "ParamVariationCount=0\r\n"]
q494_ok = variants_saved == [True] * 2 and uq494.get("ok") is True and uq494.get("steps_done") == uq494.get("steps_total")
sheets_ok = sheets_ok and q494_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and q494_ok")
print("Q-494 variants", variants_saved, file=sys.stderr)
# QUEUE Q-050: PCB → schematic. backsync – Design › Update Schematics took the board's designator (R7), comment (4k7)
# and footprint (R0603; the sheet had been changed to R0805) into Child.SchDoc: the saved sheet has all three and the
# saved board its comment. showdiff – decisions in opposite directions from ONE change order: the saved sheet has the
# board's footprint again, the saved board the sheet's comment again; the differences report names both comparison
# types and both directions. complinks – the link removed and written again by Component Links is in the saved board
uq50b = json.load(open(os.path.join(sys.argv[6], "ui_script_backsync.json")))
uq50s = json.load(open(os.path.join(sys.argv[6], "ui_script_showdiff.json")))
uq50c = json.load(open(os.path.join(sys.argv[6], "ui_script_complinks.json")))
_q50 = lambda d, f: open(os.path.join(sys.argv[6], d, f), "rb").read()
_b50s, _b50p = _q50("sample_backsync", "Child.SchDoc"), _q50("sample_backsync", "Demo.PcbDoc")
backsync_saved = [_b50s.count(b"|Text=R7|") == 1, _b50s.count(b"|Text=4k7|") == 1, _b50s.count(b"|ModelName=R0603|") == 1 and b"R0805" not in _b50s, _b50p.count(b"4k7") == 1]
_s50s, _s50p = _q50("sample_showdiff", "Child.SchDoc"), _q50("sample_showdiff", "Demo.PcbDoc")
_s50r = _q50(os.path.join("sample_showdiff", "Project Outputs for Demo"), "Differences Report - Demo.html").decode("utf-8")
showdiff_saved = [_s50s.count(b"|ModelName=R0603|") == 1 and b"R0805" not in _s50s, b"4k7" not in _s50p and _s50p.count(b"10k") == 1,
                  "Different Footprints (1)" in _s50r and "Different Comments (1)" in _s50r, "update Demo.PcbDoc" in _s50r and "update Top.SchDoc" in _s50r]
complinks_saved = [_q50("sample_complinks", "Demo.PcbDoc").count(b"|SOURCEUNIQUEID=\\CHILDSHT\\ABCDEFGH|") == 1]
q050_ok = backsync_saved == [True] * 4 and showdiff_saved == [True] * 4 and complinks_saved == [True] and all(u.get("ok") is True and u.get("steps_done") == u.get("steps_total") for u in (uq50b, uq50s, uq50c))
sheets_ok = sheets_ok and q050_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and q050_ok")
print("Q-050 backsync", f'{uq50b.get("steps_done")}/{uq50b.get("steps_total")}', backsync_saved, "showdiff", f'{uq50s.get("steps_done")}/{uq50s.get("steps_total")}', showdiff_saved, "complinks", f'{uq50c.get("steps_done")}/{uq50c.get("steps_total")}', complinks_saved, file=sys.stderr)
# QUEUE Q-104: Project Options › Comparator / ECO Generation wrote the two levels into the project file (every other
# key untouched), nothing else of the sample was saved by the script
uq104 = json.load(open(os.path.join(sys.argv[6], "ui_script_syncopts.json")))
_p104 = open(os.path.join(sys.argv[6], "sample_syncopts", "Demo.PrjPcb"), "rb").read()
syncopts_saved = [_p104.count(b"[Difference Levels]\r\nType16=0\r\n") == 1, _p104.count(b"[Modification Levels]\r\nType9=0\r\n") == 1, _p104.count(b"Type") == 2]
q104_ok = syncopts_saved == [True] * 3 and uq104.get("ok") is True and uq104.get("steps_done") == uq104.get("steps_total")
sheets_ok = sheets_ok and q104_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and q104_ok")
print("Q-104 syncopts", f'{uq104.get("steps_done")}/{uq104.get("steps_total")}', syncopts_saved, file=sys.stderr)
# RUNBOOK §4g gap 13: layoutsave stored Messages below Projects (layout.json written at exit), layoutload saw it
uls = json.load(open(os.path.join(sys.argv[6], "ui_script_layoutsave.json")))
ull = json.load(open(os.path.join(sys.argv[6], "ui_script_layoutload.json")))
layout_saved = os.path.exists(os.path.join(sys.argv[6], "layout_after_save.json"))
# QUEUE Q-019: the stored window geometry = the size run 1 resized to (1100 × 700 logical points); run 2 started with it
_ly_win = (json.load(open(os.path.join(sys.argv[6], "layout_after_save.json"))).get("window") or {}) if layout_saved else {}
layout_window = abs(float(_ly_win.get("w", 0)) - 1100) <= 2 and abs(float(_ly_win.get("h", 0)) - 700) <= 2
print("Q-019 layout window", _ly_win, file=sys.stderr)
layout_ok = layout_saved and layout_window and all(u.get("ok") is True and u.get("steps_done") == u.get("steps_total") for u in (uls, ull))
sheets_ok = sheets_ok and layout_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and layout_ok")
# RUNBOOK §4g gap 8e slice 3: a placed dimension copied (Ctrl+C / Ctrl+V, Edit › Paste), the menu copy cut (Ctrl+X) and
# pasted again, saved – 3 Dimensions6 records (the sample has none)
udc = json.load(open(os.path.join(sys.argv[6], "ui_script_dimclip.json")))
dimclip_saved = open(os.path.join(sys.argv[6], "sample_dimclip", "Demo.PcbDoc"), "rb").read().count(b"|DIMENSIONKIND=")
dimclip_ok = dimclip_saved == 3
sheets_ok = sheets_ok and udc.get("ok") is True and udc.get("steps_done") == udc.get("steps_total") and dimclip_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and udc.get(\"ok\") is True and udc.get(\"steps_done\") == udc.get(\"steps_total\") and dimcli")
# QUEUE Q-024: Properties edits a placed (saved) dimension – Text Height 1.5 mm, Unit Mils (suffix mil) – saved in its record
udp = json.load(open(os.path.join(sys.argv[6], "ui_script_dimprops.json")))
_dp = open(os.path.join(sys.argv[6], "sample_dimprops", "Demo.PcbDoc"), "rb").read()
dimprops_ok = _dp.count(b"|DIMENSIONKIND=") == 1 and all(t in _dp for t in (b"|TEXTHEIGHT=59.0551mil|", b"|TEXTDIMENSIONUNIT=Mils|", b"|TEXTSUFFIX=mil|"))
print("Q-024 dimprops", dimprops_ok, file=sys.stderr)
sheets_ok = sheets_ok and udp.get("ok") is True and udp.get("steps_done") == udp.get("steps_total") and dimprops_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and udp.get(\"ok\") is True and udp.get(\"steps_done\") == udp.get(\"steps_total\") and dimpro")
# QUEUE Q-076: the associative dimension followed pad A2 (reference 843.3071 mil, still Pad), a free one placed with
# numpad + / Shift+Space and turned to 0° in Properties – 3 Dimensions6 records, all on Mechanical 1 at 0°
udf = json.load(open(os.path.join(sys.argv[6], "ui_script_dimfollow.json")))
_df = open(os.path.join(sys.argv[6], "sample_dimfollow", "Dimensions", "Dimensions.PcbDoc"), "rb").read()
dimfollow_ok = _df.count(b"|DIMENSIONKIND=") == 3 and b"|REFERENCE1OBJECTSTRING=Pad|REFERENCE1POINTX=843.3071mil|" in _df and _df.count(b"|DIMENSIONLAYER=MECHANICAL1|") == 3 and _df.count(b"|ANGLE= 0.00000000000000E+0000") == 3
print("Q-076 dimfollow", dimfollow_ok, file=sys.stderr)
sheets_ok = sheets_ok and udf.get("ok") is True and udf.get("steps_done") == udf.get("steps_total") and dimfollow_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and udf.get(\"ok\") is True and udf.get(\"steps_done\") == udf.get(\"steps_total\") and dimfol")
# QUEUE Q-092: the compile mask placed over R1 was saved active – one record 211 on Child.SchDoc, no collapsed key
ucm = json.load(open(os.path.join(sys.argv[6], "ui_script_compilemask.json")))
_cm = _cfb_stream(os.path.join(sys.argv[6], "sample_compilemask", "Child.SchDoc"), "FileHeader")
compilemask_ok = _cm.count(b"|RECORD=211|") == 1 and b"Collapsed=" not in _cm and ucm.get("ok") is True and ucm.get("steps_done") == ucm.get("steps_total")
print("Q-092 compilemask", compilemask_ok, file=sys.stderr)
sheets_ok = sheets_ok and compilemask_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and compilemask_ok")
# QUEUE Q-119: the mask placed collapsed from the paused tool, expanded, resized / turned / mirrored and undone – saved
# as one active record 211 with the factory fill colour
ucm2 = json.load(open(os.path.join(sys.argv[6], "ui_script_compilemask2.json")))
_cm2 = _cfb_stream(os.path.join(sys.argv[6], "sample_compilemask2", "Child.SchDoc"), "FileHeader")
compilemask2_ok = _cm2.count(b"|RECORD=211|") == 1 and b"Collapsed=" not in _cm2 and b"|AreaColor=16448250" in _cm2 and b"|LineWidth=2" in _cm2 and ucm2.get("ok") is True and ucm2.get("steps_done") == ucm2.get("steps_total")
print("Q-119 compilemask2", compilemask2_ok, file=sys.stderr)
sheets_ok = sheets_ok and compilemask2_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and compilemask2_ok")
# QUEUE Q-122: q122smd – the courtyard of a component without 3D body is its Component Clearance body; Interactive
# Routing leaves / enters SMD pads by the stubs SMD To Corner + SMD Entry allow; the saved board keeps the courtyard
# layer type and holds the routed STUB tracks (stub, route, stub: 3 or more on the top layer)
uq122 = json.load(open(os.path.join(sys.argv[6], "ui_script_q122smd.json")))
_q122p = os.path.join(sys.argv[6], "sample_q122smd", "Courtyard", "Courtyard.PcbDoc")
_q122b = _cfb_stream(_q122p, "Board6/Data") if os.path.isfile(_q122p) else b""
_q122t = _cfb_stream(_q122p, "Tracks6/Data") if os.path.isfile(_q122p) else b""
_q122n, _q122i = 0, 0
while _q122i + 10 <= len(_q122t):
    _q122l = int.from_bytes(_q122t[_q122i + 1:_q122i + 5], "little")
    _q122n += _q122t[_q122i] == 4 and _q122t[_q122i + 5] == 1 and int.from_bytes(_q122t[_q122i + 8:_q122i + 10], "little") == 6
    _q122i += 5 + _q122l
q122_ok = _q122b.count(b"|LAYER71MECHKIND=CourtyardTop") == 1 and _q122n >= 3 and uq122.get("ok") is True and uq122.get("steps_done") == uq122.get("steps_total")
print("Q-122 q122smd", q122_ok, uq122.get("steps_done"), "/", uq122.get("steps_total"), "stub tracks", _q122n, file=sys.stderr)
sheets_ok = sheets_ok and q122_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and q122_ok")
# QUEUE Q-132: rename – Start page / About say Tracetium with the T mark; the previous name's settings were taken over
# once: the recent list copied into rename_cfg with the marker file, the old folder unchanged
urn = json.load(open(os.path.join(sys.argv[6], "ui_script_rename.json")))
_rn_cfg = os.path.join(sys.argv[6], "rename_cfg")
_rn_copy = open(os.path.join(_rn_cfg, "recent_projects.txt")).read() if os.path.isfile(os.path.join(_rn_cfg, "recent_projects.txt")) else ""
_rn_old = open(os.path.join(sys.argv[6], "rename_old", "recent_projects.txt")).read()
rename_ok = "TakenOver.PrjPcb" in _rn_copy and os.path.isfile(os.path.join(_rn_cfg, "migrated_from_previous_name.txt")) and _rn_old == "/taken-over/TakenOver.PrjPcb\n" and urn.get("ok") is True and urn.get("steps_done") == urn.get("steps_total")
print("Q-132 rename", rename_ok, file=sys.stderr)
sheets_ok = sheets_ok and rename_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and rename_ok")
# QUEUE Q-139 / D-069: test windows never take the focus – nofocus: not the foreground window at start and end, real
# OS input (XTest here, posted window messages on Windows) at File dropped (pointer events counted), the File menu
# stayed closed until the script's own click opened it
unf = json.load(open(os.path.join(sys.argv[6], "ui_script_nofocus.json")))
_nf_drop = next((x["detail"] for x in unf.get("steps", []) if x["path"].startswith("the real pointer events were dropped")), "")
nofocus_ok = unf.get("ok") is True and unf.get("steps_done") == unf.get("steps_total") and "dropped OS input: pointer" in _nf_drop
print("Q-139 nofocus", nofocus_ok, unf.get("steps_done"), "/", unf.get("steps_total"), _nf_drop, file=sys.stderr)
sheets_ok = sheets_ok and nofocus_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and nofocus_ok")
# QUEUE Q-123: connpref1 / connpref2 – the connection-line options of View Configuration kept in the config folder
# (connections.json: All Connections in Single Layer Mode, #FF0000) and seen again by the second process; Edit Net ›
# Connection Color #00FF00 saved in DP_P's Nets6 record (0x00BBGGRR = 65280)
import re as _re_q123
ucp1 = json.load(open(os.path.join(sys.argv[6], "ui_script_connpref1.json")))
ucp2 = json.load(open(os.path.join(sys.argv[6], "ui_script_connpref2.json")))
try:
    _cp_opts = json.load(open(os.path.join(sys.argv[6], "connpref_after1.json")))
except Exception:
    _cp_opts = {}
_cp_n = _cfb_stream(os.path.join(sys.argv[6], "sample_connpref", "Demo.PcbDoc"), "Nets6/Data")
_cp_rec = [r for r in _cp_n.split(b"\x00") if b"|NAME=DP_P|" in r]
connpref_ok = len(_cp_rec) == 1 and _re_q123.search(rb"\|COLOR=65280(\||$)", _cp_rec[0]) is not None and _cp_opts.get("all_connections_single") is True and _cp_opts.get("connection_color") == [255, 0, 0] and all(u.get("ok") is True and u.get("steps_done") == u.get("steps_total") for u in (ucp1, ucp2))
print("Q-123 connpref", connpref_ok, ucp1.get("steps_done"), "/", ucp1.get("steps_total"), ucp2.get("steps_done"), "/", ucp2.get("steps_total"), "options", _cp_opts, file=sys.stderr)
sheets_ok = sheets_ok and connpref_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and connpref_ok")
# QUEUE Q-124: q124filter – Find Similar takes pours only on the active layer (0 on top, 1 on bottom), Mask draws the
# board in one grey, the Filter panel's reference query / unknown keyword / History / Query Helper, the Messages panel
# scrolled to its newest row (every check is a step of the script)
uq124 = json.load(open(os.path.join(sys.argv[6], "ui_script_q124filter.json")))
q124_ok = uq124.get("ok") is True and uq124.get("steps_done") == uq124.get("steps_total")
print("Q-124 q124filter", q124_ok, uq124.get("steps_done"), "/", uq124.get("steps_total"), file=sys.stderr)
sheets_ok = sheets_ok and q124_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and q124_ok")
# QUEUE Q-097: Send To Back Of through the overlap chooser – the rectangle over R1 was saved directly before the part
udo = json.load(open(os.path.join(sys.argv[6], "ui_script_drawof.json")))
_do = _cfb_stream(os.path.join(sys.argv[6], "sample_drawof", "Child.SchDoc"), "FileHeader").split(b"|RECORD=")
_do_r = [k for k, r in enumerate(_do) if r.startswith(b"14|") and b"|Location.X=260|Location.Y=240|Corner.X=340|Corner.Y=360|" in r]
_do_c = [k for k, r in enumerate(_do) if r.startswith(b"1|")]
drawof_ok = len(_do_r) == 1 and len(_do_c) == 1 and _do_r[0] + 1 == _do_c[0] and udo.get("ok") is True and udo.get("steps_done") == udo.get("steps_total")
print("Q-097 drawof", drawof_ok, _do_r, _do_c, file=sys.stderr)
sheets_ok = sheets_ok and drawof_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and drawof_ok")
# QUEUE Q-101: Polygon Pour Manager – New Polygon from › Selected Polygon (two pours saved) and New Polygon Class POURS
# (a Classes6 KIND=7 record listing the new pour)
upm2 = json.load(open(os.path.join(sys.argv[6], "ui_script_pourmgr2.json")))
_pm2 = os.path.join(sys.argv[6], "sample_pourmgr2", "Demo.PcbDoc")
_pm2_cls = _cfb_stream(_pm2, "Classes6/Data")
_pm2_pol = _cfb_stream(_pm2, "Polygons6/Data")
pourmgr2_ok = b"|NAME=POURS|KIND=7|SUPERCLASS=FALSE|M0=" in _pm2_cls and _pm2_pol.count(b"|POLYGONTYPE=") == 2 and upm2.get("ok") is True and upm2.get("steps_done") == upm2.get("steps_total")
print("Q-101 pourmgr2", pourmgr2_ok, file=sys.stderr)
sheets_ok = sheets_ok and pourmgr2_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and pourmgr2_ok")
# QUEUE Q-102: rq2 – no track of 1 … 5 file units (Place › Line leaves no corner jog), the corner Gloss Selected curved
# with Hugging Style Rounded is an arc in a new Arcs6 storage, SIG's net record carries LOOPREMOVAL=FALSE (Edit Net)
urq2 = json.load(open(os.path.join(sys.argv[6], "ui_script_rq2.json")))
_rq2 = os.path.join(sys.argv[6], "sample_rq2", "Demo.PcbDoc")
_rq2_tr = _cfb_stream(_rq2, "Tracks6/Data")
_rq2_jogs, _rq2_i = 0, 0
while _rq2_i + 5 <= len(_rq2_tr):
    _rq2_n = _st.unpack("<I", _rq2_tr[_rq2_i + 1:_rq2_i + 5])[0]
    _rq2_r = _rq2_tr[_rq2_i + 5:_rq2_i + 5 + _rq2_n]
    if len(_rq2_r) >= 29:
        _rq2_c = _st.unpack("<4i", _rq2_r[13:29])
        if 0 < abs(_rq2_c[2] - _rq2_c[0]) + abs(_rq2_c[3] - _rq2_c[1]) <= 5:
            _rq2_jogs += 1
    _rq2_i += 5 + _rq2_n
_rq2_b = open(_rq2, "rb").read()
_rq2_loops = _re.search(rb"NAME=SIG\|[^\x00]*LOOPREMOVAL=FALSE", _cfb_stream(_rq2, "Nets6/Data")) is not None
rq2_ok = _rq2_jogs == 0 and (_arcs6 in _rq2_b) and (_arcs6 not in _ta0) and _rq2_loops and urq2.get("ok") is True and urq2.get("steps_done") == urq2.get("steps_total")
print("Q-102 rq2", rq2_ok, "jogs", _rq2_jogs, "loops", _rq2_loops, file=sys.stderr)
sheets_ok = sheets_ok and rq2_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and rq2_ok")
# QUEUE Q-129: q129 – Hugging Style while dragging: the dragged SIG corners (Rounded) and the DP_P route pushed by the
# SIG via (Mixed: arcs centred on the via) saved as arcs – at least 3 Arcs6 records; the DP_P route ended at P2 by
# Automatically Terminate Routing (on by default)
uq129 = json.load(open(os.path.join(sys.argv[6], "ui_script_q129.json")))
_q129_a = _cfb_stream(os.path.join(sys.argv[6], "sample_q129", "Demo.PcbDoc"), "Arcs6/Data") or b""
_q129_n, _q129_i = 0, 0
while _q129_i + 5 <= len(_q129_a):
    _q129_n += 1
    _q129_i += 5 + _st.unpack("<I", _q129_a[_q129_i + 1:_q129_i + 5])[0]
q129_ok = _q129_n >= 3 and uq129.get("ok") is True and uq129.get("steps_done") == uq129.get("steps_total")
print("Q-129 q129", q129_ok, uq129.get("steps_done"), "/", uq129.get("steps_total"), "arcs", _q129_n, file=sys.stderr)
sheets_ok = sheets_ok and q129_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and q129_ok")
# QUEUE Q-126: q126 – Modify Board Shape in 90° with arc: the saved board record has an arc vertex (KIND<n>=1); the
# 45° hatched pour exploded into tracks and free regions: at least 30 Tracks6 and 3 to 60 Regions6 records saved
# (R-Q-126: the solid border copper is no longer sliced into ~115 pieces – the old minimum of 100 asserted that defect)
uq126 = json.load(open(os.path.join(sys.argv[6], "ui_script_q126.json")))
_q126d = os.path.join(sys.argv[6], "sample_q126", "Demo.PcbDoc")
_q126_arc = _re.search(r"\|KIND\d+=1\|", _cfb_stream(_q126d, "Board6/Data").decode("latin1")) is not None
def _q126_count(st):
    a = _cfb_stream(_q126d, st) or b""
    n, i = 0, 0
    while i + 5 <= len(a):
        n += 1
        i += 5 + _st.unpack("<I", a[i + 1:i + 5])[0]
    return n
_q126_t, _q126_r = _q126_count("Tracks6/Data"), _q126_count("Regions6/Data")
q126_ok = _q126_arc and _q126_t >= 30 and 3 <= _q126_r <= 60 and uq126.get("ok") is True and uq126.get("steps_done") == uq126.get("steps_total")
print("Q-126 q126", q126_ok, uq126.get("steps_done"), "/", uq126.get("steps_total"), "arc", _q126_arc, "tracks", _q126_t, "regions", _q126_r, file=sys.stderr)
sheets_ok = sheets_ok and q126_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and q126_ok")
# QUEUE Q-136: q136 – the saved board record holds three vertical guides: placed at x = 20 mm, pasted at 30 mm, the
# duplicate cut and pasted again at 35 mm; no fourth
uq136 = json.load(open(os.path.join(sys.argv[6], "ui_script_q136.json")))
_q136b = _cfb_stream(os.path.join(sys.argv[6], "sample_q136", "Demo.PcbDoc"), "Board6/Data").decode("latin1")
q136_saved = [n in _q136b for n in ("|GU0_X1=787.4016mil|GU0_Y1=-99999mil|GU0_X2=787.4016mil|GU0_Y2=99999mil|", "|GU1_X1=1181.1024mil|GU1_Y1=-99999mil|GU1_X2=1181.1024mil|GU1_Y2=99999mil|", "|GU2_X1=1377.9528mil|GU2_Y1=-99999mil|GU2_X2=1377.9528mil|GU2_Y2=99999mil|")] + ["|GU3_" not in _q136b]
q136_ok = q136_saved == [True] * 4 and uq136.get("ok") is True and uq136.get("steps_done") == uq136.get("steps_total")
print("Q-136 q136", q136_ok, uq136.get("steps_done"), "/", uq136.get("steps_total"), q136_saved, file=sys.stderr)
sheets_ok = sheets_ok and q136_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and q136_ok")
# QUEUE Q-144 (P-pcb-0512): q144 – the saved board holds the free tracks of the sample track's shape (dx 370 mil,
# horizontal) at (630,600) mil (the original) and ~(1115,1200) mil (the cut copy pasted again with its reference point on
# the cursor), none at ~(920,980) mil (the first paste, cut)
uq144 = json.load(open(os.path.join(sys.argv[6], "ui_script_q144.json")))
_q144 = open(os.path.join(sys.argv[6], "sample_q144", "Demo.PcbDoc"), "rb").read()
_q144_t = sorted({_st.unpack_from("<4i", _q144, m.start()) for m in _re.finditer(b"(?=(....)(....)(....)\\2)", _q144, _re.S)})
_q144_t = [(round(t[0] / 10000), round(t[1] / 10000)) for t in _q144_t if t[2] - t[0] == 3700000 and 0 < t[1] < 200000000]
_q144_near = lambda x, y: sum(abs(a - x) <= 6 and abs(b - y) <= 6 for a, b in _q144_t)
q144_saved = [len(_q144_t), _q144_near(630, 600), _q144_near(1115, 1200), _q144_near(920, 980)]
q144_ok = q144_saved == [2, 1, 1, 0] and uq144.get("ok") is True and uq144.get("steps_done") == uq144.get("steps_total")
print("Q-144 q144", q144_ok, uq144.get("steps_done"), "/", uq144.get("steps_total"), q144_saved, _q144_t, file=sys.stderr)
sheets_ok = sheets_ok and q144_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and q144_ok")
# QUEUE Q-479: copyref – the saved track records (1e-4 mil): the original track, the copy turned by Space and then cut is
# gone from its first place, the pasted cut stands flipped by L on the bottom layer (32) at the exact end points
ucref = json.load(open(os.path.join(sys.argv[6], "ui_script_copyref.json")))
_crd = _cfb_stream(os.path.join(sys.argv[6], "sample_copyref", "Demo.PcbDoc"), "Tracks6/Data")
_cr = [[_crd[m.start() - 13] for m in _re.finditer(_re.escape(_st.pack("<4i", *t)), _crd)] for t in ((6300000, 6000000, 10000000, 6000000), (13795276, 6300000, 13795276, 10000000), (10929134, 10237008, 10929134, 13937008))]
copyref_ok = _cr == [[1], [32], []] and ucref.get("ok") is True and ucref.get("steps_done") == ucref.get("steps_total")
print("Q-479 copyref", copyref_ok, ucref.get("steps_done"), "/", ucref.get("steps_total"), _cr, file=sys.stderr)
sheets_ok = sheets_ok and copyref_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and copyref_ok")
# QUEUE Q-145 (P-pcb-0435): q145 – Measure Distance (result window, clipboard, overlay cleared by Shift+C, Ctrl+M) is
# checked by the ui-script itself; nothing is saved
uq145 = json.load(open(os.path.join(sys.argv[6], "ui_script_q145.json")))
q145_ok = uq145.get("ok") is True and uq145.get("steps_done") == uq145.get("steps_total")
print("Q-145 q145", q145_ok, uq145.get("steps_done"), "/", uq145.get("steps_total"), file=sys.stderr)
sheets_ok = sheets_ok and q145_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and q145_ok")
# QUEUE Q-118 (R5 DFM check phase 1): dfm – Tools › DFM Check… against a bundled maker profile (window, findings in
# Messages, markers, jump, reset) is checked by the ui-script itself; the check is offline and saves nothing
uq118 = json.load(open(os.path.join(sys.argv[6], "ui_script_dfm.json")))
q118_ok = uq118.get("ok") is True and uq118.get("steps_done") == uq118.get("steps_total")
print("Q-118 dfm", q118_ok, uq118.get("steps_done"), "/", uq118.get("steps_total"), file=sys.stderr)
sheets_ok = sheets_ok and q118_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and q118_ok")
# QUEUE Q-151: dfmfiles – Tools › DFM Check… on the board's fabrication files (Gerber / drill / job files read back)
# is checked by the ui-script itself; the report page it wrote names the folder of files, the result and the checks
uq151 = json.load(open(os.path.join(sys.argv[6], "ui_script_dfmfiles.json")))
_q151p = os.path.join(sys.argv[6], "sample_dfmfiles", "Violations", "Project Outputs for Violations", "DFM Check - Violations.html")
_q151t = open(_q151p, encoding="utf-8").read() if os.path.isfile(_q151p) else ""
dfmfiles_saved = ["<title>DFM Check – Violations.PcbDoc</title>" in _q151t,
                  "the fabrication files in " in _q151t and "7 errors, 2 warnings" in _q151t,
                  "not checked – the files do not carry it" in _q151t and "<h2>Copper balance</h2>" in _q151t,
                  _q151t.count("tracetium://Violations.PcbDoc?at=") == 9]
q151_ok = dfmfiles_saved == [True] * 4 and uq151.get("ok") is True and uq151.get("steps_done") == uq151.get("steps_total")
print("Q-151 dfmfiles", q151_ok, uq151.get("steps_done"), "/", uq151.get("steps_total"), dfmfiles_saved, file=sys.stderr)
sheets_ok = sheets_ok and q151_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and q151_ok")
# QUEUE Q-357: fabview – File › Open Fabrication Files… on the files the board's Gerber output wrote (layer list, click,
# measuring, DFM check, Esc) is checked by the ui-script itself; here: the screenshot is a picture and the viewer put
# nothing beside the project (no DFM report page)
uq357 = json.load(open(os.path.join(sys.argv[6], "ui_script_fabview.json")))
_q357dir = os.path.join(sys.argv[6], "sample_fabview")
_q357png = os.path.join(_q357dir, "fabview.png")
_q357shot = os.path.isfile(_q357png) and open(_q357png, "rb").read(8) == b"\x89PNG\r\n\x1a\n"
_q357out = os.path.join(_q357dir, "Violations", "Project Outputs for Violations")
_q357only = os.path.isdir(_q357out) and os.listdir(_q357out) == ["Gerber"]
q357_ok = _q357shot and _q357only and uq357.get("ok") is True and uq357.get("steps_done") == uq357.get("steps_total")
print("Q-357 fabview", q357_ok, uq357.get("steps_done"), "/", uq357.get("steps_total"), "screenshot", _q357shot, "only the Gerber folder", _q357only, file=sys.stderr)
sheets_ok = sheets_ok and q357_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and q357_ok")
# QUEUE Q-183: regionbad – the sample board with a damaged pour fill region (ring count larger than its record, patched
# once) opens and Repour All works; the ui-script checks the window, here: the patch hit exactly once
uq183 = json.load(open(os.path.join(sys.argv[6], "ui_script_regionbad.json")))
_q183hits = open(os.path.join(sys.argv[6], "patch_regionbad.txt")).read().strip() if os.path.isfile(os.path.join(sys.argv[6], "patch_regionbad.txt")) else ""
q183_ok = _q183hits == "1" and uq183.get("ok") is True and uq183.get("steps_done") == uq183.get("steps_total")
print("Q-183 regionbad", q183_ok, uq183.get("steps_done"), "/", uq183.get("steps_total"), "patch hits", _q183hits, file=sys.stderr)
sheets_ok = sheets_ok and q183_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and q183_ok")
# QUEUE Q-227 phase 2: unsupported – Top.SchDoc with two records patched to numbers the model has no kind for (both
# patches hit exactly once): one Messages line, two placeholders, the row jumps to the first (ui-script); the headless
# --render-inventory: sample project 0 silent / 0 placeholder (exit 0), patched sheet 2 placeholders of records 97 and
# 98 (exit 0), with the test hook 1 silent (exit 3); the reports hold numbers only (no file name)
uq227 = json.load(open(os.path.join(sys.argv[6], "ui_script_unsupported.json")))
def _q227(name):
    try:
        f = os.path.join(sys.argv[6], name)
        return (json.load(open(f)), open(f).read()) if name.endswith(".json") else open(f).read().strip()
    except Exception as e:
        return ({"error": str(e)}, "") if name.endswith(".json") else ""
(_ri, _rit), (_riu, _riut), (_ris, _rist) = _q227("render_inventory.json"), _q227("render_inventory_unsupported.json"), _q227("render_inventory_silent.json")
_riu_ph = sorted((r.get("record"), r.get("placeholder")) for sh in _riu.get("sheets", []) for r in sh.get("rows", []) if r.get("placeholder"))
q227_inv = [_q227("patch_unsupported.txt") == "1 1", _q227("render_inventory_codes.txt") == "0 0 3",
            _ri.get("ok") is True and _ri.get("documents", 0) >= 2 and _ri.get("silent") == 0 and _ri.get("placeholder") == 0 and _ri.get("objects", 0) > 0,
            _riu.get("ok") is True and _riu.get("silent") == 0 and _riu_ph == [(97, 1), (98, 1)]
            and [sh.get("paint", {}).get("unsupported") for sh in _riu.get("sheets", [])] == [2],
            _ris.get("ok") is False and _ris.get("silent") == 1,
            not any(x in t for t in (_rit, _riut, _rist) for x in ("SchDoc", "PrjPcb", "sample"))]
q227_ok = q227_inv == [True] * 6 and uq227.get("ok") is True and uq227.get("steps_done") == uq227.get("steps_total")
print("Q-227 unsupported", q227_ok, q227_inv, f'{uq227.get("steps_done")}/{uq227.get("steps_total")}', file=sys.stderr)
sheets_ok = sheets_ok and q227_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and q227_ok")
# QUEUE Q-228 phase 1: linestyle – Top.SchDoc with three records turned into a dash-dot line, a dotted polyline and a
# dashed polyline (all three patches hit once): three styled lines drawn as dashes and dots, none a placeholder, the
# dash-dot line can be selected (ui-script); the Smart PDF page: the dash-dot line (3000 mil, Small) is 42 strokes of
# 0.907 mm on y = 76.2 mm with 42 discs between them – whole periods of the width class, as the reference export
uq228 = json.load(open(os.path.join(sys.argv[6], "ui_script_linestyle.json")))
_q228hits = _q227("patch_linestyle.txt")
_q228_pp = os.path.join(sys.argv[6], "sample_linestyle", "Project Outputs for Demo", "PDF", "Demo.pdf")
_q228_l = open(_q228_pp, "rb").read().split(b"\n") if os.path.exists(_q228_pp) else []
def _q228n(x, drop):
    try:
        return [float(t) for t in x.split() if t not in drop]
    except ValueError:
        return []
_q228_s = [v for v in (_q228n(x, (b"m", b"l", b"S")) for x in _q228_l if x.endswith(b" l S")) if len(v) == 4 and abs(v[1] - 76.2) < 0.01 and abs(v[3] - 76.2) < 0.01 and 152.3 < v[0] < 228.7]
_q228_d = [v for v in (_q228n(x, (b"m", b"l", b"h", b"f")) for x in _q228_l if x.endswith(b" h f")) if len(v) == 48 and abs(sum(v[1::2]) / 24 - 76.2) < 0.01]
q228_pdf = [len(_q228_s) == 42 and all(abs(v[2] - v[0] - 0.907) < 0.002 for v in _q228_s), len(_q228_d) == 42]
q228_ok = _q228hits == "1 1 1" and q228_pdf == [True, True] and uq228.get("ok") is True and uq228.get("steps_done") == uq228.get("steps_total")
print("Q-228 linestyle", q228_ok, q228_pdf, len(_q228_s), len(_q228_d), f'{uq228.get("steps_done")}/{uq228.get("steps_total")}', "patch hits", _q228hits, file=sys.stderr)
sheets_ok = sheets_ok and q228_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and q228_ok")
# QUEUE Q-228 phase 2: portlook – the sample with the port SIG of Child.SchDoc made an input (a wire ends on its
# Location end) and one record of Top.SchDoc turned into an unconnected output port, Alignment 2 (both patches hit
# once): each sheet draws its port in the measured look with one arrow tip, no placeholder, Top's port can be selected
# (ui-script); the Smart PDF pages have both bodies as filled 5-corner paths – SIG with its tip on the wired
# Location end (127.0, 50.8) mm, the output with its tip on the far end (190.5, 76.2) mm
uq228p = json.load(open(os.path.join(sys.argv[6], "ui_script_portlook.json")))
_q228phits = _q227("patch_portlook.txt")
_q228p_pp = os.path.join(sys.argv[6], "sample_portlook", "Project Outputs for Demo", "PDF", "Demo.pdf")
_q228p_l = open(_q228p_pp, "rb").read().split(b"\n") if os.path.exists(_q228p_pp) else []
_q228p_f = [v for v in (_q228n(x, (b"m", b"l", b"h", b"f")) for x in _q228p_l if x.endswith(b" h f")) if len(v) == 10]
def _q228p_has(want):
    return any(all(abs(a - b) < 0.01 for a, b in zip(v, want)) for v in _q228p_f)
q228p_pdf = [_q228p_has((128.27, 52.07, 142.24, 52.07, 142.24, 49.53, 128.27, 49.53, 127.0, 50.8)),
             _q228p_has((152.4, 77.47, 189.23, 77.47, 190.5, 76.2, 189.23, 74.93, 152.4, 74.93))]
q228p_ok = _q228phits == "1 1" and q228p_pdf == [True, True] and uq228p.get("ok") is True and uq228p.get("steps_done") == uq228p.get("steps_total")
print("Q-228 portlook", q228p_ok, q228p_pdf, len(_q228p_f), f'{uq228p.get("steps_done")}/{uq228p.get("steps_total")}', "patch hits", _q228phits, file=sys.stderr)
sheets_ok = sheets_ok and q228p_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and q228p_ok")
# QUEUE Q-228 phase 3: entrylook – the sample with the right-side input entry LIN_TX given the arrow kind Arrow (the
# patch hits once): Top.SchDoc draws both entries in the measured look, two pointed ends, one Arrow, no placeholder
# (ui-script); the Smart PDF page has IN_POS as a filled 5-corner path with its tip on the symbol edge (25.4, 106.68) mm
# and the head piece of LIN_TX with its tip 120 mil inside the right edge (73.152, 121.92) mm (corner sets, any order)
uq228e = json.load(open(os.path.join(sys.argv[6], "ui_script_entrylook.json")))
_q228ehits = _q227("patch_entrylook.txt")
_q228e_pp = os.path.join(sys.argv[6], "sample_entrylook", "Project Outputs for Demo", "PDF", "Demo.pdf")
_q228e_l = open(_q228e_pp, "rb").read().split(b"\n") if os.path.exists(_q228e_pp) else []
_q228e_f = [v for v in (_q228n(x, (b"m", b"l", b"h", b"f")) for x in _q228e_l if x.endswith(b" h f")) if v]
def _q228e_has(want):
    return any(len(v) == 2 * len(want) and all(any(abs(v[2 * k] - wx) < 0.01 and abs(v[2 * k + 1] - wy) < 0.01 for k in range(len(want))) for wx, wy in want) for v in _q228e_f)
q228e_pdf = [_q228e_has(((25.4, 106.68), (26.416, 107.696), (29.21, 107.696), (29.21, 105.664), (26.416, 105.664))),
             _q228e_has(((74.1172, 122.174), (73.152, 121.92), (74.1172, 121.666)))]
q228e_ok = _q228ehits == "1" and q228e_pdf == [True, True] and uq228e.get("ok") is True and uq228e.get("steps_done") == uq228e.get("steps_total")
print("Q-228 entrylook", q228e_ok, q228e_pdf, len(_q228e_f), f'{uq228e.get("steps_done")}/{uq228e.get("steps_total")}', "patch hits", _q228ehits, file=sys.stderr)
sheets_ok = sheets_ok and q228e_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and q228e_ok")
# QUEUE Q-228: noerclook – the sample with the No ERC marker of Child.SchDoc (Orientation 1) turned into a Triangle
# (the patch hits once): Child.SchDoc draws one No ERC marker as the Triangle, no placeholder, it can be selected
# (ui-script); the Smart PDF page has it as a filled 3-corner path with its apex on the hot spot (177.8, 63.5) mm and the
# top edge 46.19 mil above, 53.33 mil wide – the reference export (corner set, any order)
uq228n = json.load(open(os.path.join(sys.argv[6], "ui_script_noerclook.json")))
_q228nhits = _q227("patch_noerclook.txt")
_q228n_pp = os.path.join(sys.argv[6], "sample_noerclook", "Project Outputs for Demo", "PDF", "Demo.pdf")
_q228n_l = open(_q228n_pp, "rb").read().split(b"\n") if os.path.exists(_q228n_pp) else []
_q228n_f = [v for v in (_q228n(x, (b"m", b"l", b"h", b"f")) for x in _q228n_l if x.endswith(b" h f")) if v]
_q228n_want = ((177.8, 63.5), (178.4774, 64.6733), (177.1226, 64.6733))
q228n_pdf = any(len(v) == 6 and all(any(abs(v[2 * k] - wx) < 0.01 and abs(v[2 * k + 1] - wy) < 0.01 for k in range(3)) for wx, wy in _q228n_want) for v in _q228n_f)
q228n_ok = _q228nhits == "1" and q228n_pdf and uq228n.get("ok") is True and uq228n.get("steps_done") == uq228n.get("steps_total")
print("Q-228 noerclook", q228n_ok, q228n_pdf, len(_q228n_f), f'{uq228n.get("steps_done")}/{uq228n.get("steps_total")}', "patch hits", _q228nhits, file=sys.stderr)
sheets_ok = sheets_ok and q228n_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and q228n_ok")
# QUEUE Q-230: harnesslook – the sample's Harness/Harness.SchDoc keeps its harness objects in the second record list
# (stream Additional): drawn 2 connectors / 2 entries / 1 type / 2 signal harnesses / 1 harness port, no placeholder; the
# port moved, saved, reopened with the same harness objects (ui-script); the saved file still holds the four record
# kinds; the Smart PDF page has the measured colours #CBDAFF outer stroke, #EDF2FB connector fill, #D5E4FF port fill
uq230 = json.load(open(os.path.join(sys.argv[6], "ui_script_harnesslook.json")))
_q230d = os.path.join(sys.argv[6], "sample_harnesslook", "Harness")
_q230s = open(os.path.join(_q230d, "Harness.SchDoc"), "rb").read() if os.path.exists(os.path.join(_q230d, "Harness.SchDoc")) else b""
q230_saved = all(b"|RECORD=%d|" % r in _q230s for r in (215, 216, 217, 218))
_q230pp = os.path.join(_q230d, "Project Outputs for Harness", "PDF", "Harness.pdf")
_q230l = set(open(_q230pp, "rb").read().split(b"\n")) if os.path.exists(_q230pp) else set()
q230_pdf = [w in _q230l for w in (b"0.796 0.855 1 RG", b"0.929 0.949 0.984 rg", b"0.835 0.894 1 rg")]
q230_ok = q230_saved and q230_pdf == [True, True, True] and uq230.get("ok") is True and uq230.get("steps_done") == uq230.get("steps_total")
print("Q-230 harnesslook", q230_ok, "saved", q230_saved, "pdf", q230_pdf, f'{uq230.get("steps_done")}/{uq230.get("steps_total")}', file=sys.stderr)
sheets_ok = sheets_ok and q230_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and q230_ok")
# QUEUE Q-228: pinsymlook – the sample with pin 1 of R1 on Child.SchDoc (pointing up from the body edge) turned into an
# I/O pin (the patch hits once): Child.SchDoc draws its two direction triangles, no placeholder (ui-script); the Smart
# PDF page has both as filled 3-corner paths – inner tip on the body edge (76.2, 81.28) mm, base 60 mil out; outer base
# 70 mil, tip 130 mil out – the reference export of the pin scratch sheet (corner sets, any order)
uq228y = json.load(open(os.path.join(sys.argv[6], "ui_script_pinsymlook.json")))
_q228yhits = _q227("patch_pinsymlook.txt")
_q228y_pp = os.path.join(sys.argv[6], "sample_pinsymlook", "Project Outputs for Demo", "PDF", "Demo.pdf")
_q228y_l = open(_q228y_pp, "rb").read().split(b"\n") if os.path.exists(_q228y_pp) else []
_q228y_f = [v for v in (_q228n(x, (b"m", b"l", b"h", b"f")) for x in _q228y_l if x.endswith(b" h f")) if v]
_q228y_want = (((76.2, 81.28), (75.692, 82.804), (76.708, 82.804)), ((76.2, 84.582), (75.692, 83.058), (76.708, 83.058)))
q228y_pdf = [any(len(v) == 6 and all(any(abs(v[2 * k] - wx) < 0.01 and abs(v[2 * k + 1] - wy) < 0.01 for k in range(3)) for wx, wy in w) for v in _q228y_f) for w in _q228y_want]
q228y_ok = _q228yhits == "1" and q228y_pdf == [True, True] and uq228y.get("ok") is True and uq228y.get("steps_done") == uq228y.get("steps_total")
print("Q-228 pinsymlook", q228y_ok, q228y_pdf, len(_q228y_f), f'{uq228y.get("steps_done")}/{uq228y.get("steps_total")}', "patch hits", _q228yhits, file=sys.stderr)
sheets_ok = sheets_ok and q228y_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and q228y_ok")
# QUEUE Q-228: imagelook – Top.SchDoc of the sample draws its embedded logo (64 x 64 PNG, transparent corners), no
# placeholder (ui-script); the Smart PDF holds it as one image XObject at source resolution with an /SMask whose
# samples keep the transparency, drawn in the Location / Corner box 9800..10400 x 600..1200 mil (reference export:
# image + soft mask, exactly in the box)
uq228i = json.load(open(os.path.join(sys.argv[6], "ui_script_imagelook.json")))
_q228i_pp = os.path.join(sys.argv[6], "sample_imagelook", "Project Outputs for Demo", "PDF", "Demo.pdf")
_q228i_b = open(_q228i_pp, "rb").read() if os.path.exists(_q228i_pp) else b""
import re as _q228i_re, zlib as _q228i_z
_q228i_do = any((lambda v: len(v) == 6 and all(abs(a - b) < 0.02 for a, b in zip(v, (15.24, 0.0, 0.0, 15.24, 248.92, 15.24))))(_q228n(x, (b"q", b"cm", b"/I1", b"Do", b"Q"))) for x in _q228i_b.split(b"\n") if x.endswith(b"cm /I1 Do Q"))
_q228i_rgb = b"/Subtype /Image /Width 64 /Height 64 /ColorSpace /DeviceRGB /BitsPerComponent 8 /SMask " in _q228i_b
_q228i_m = _q228i_re.search(rb"/Width 64 /Height 64 /ColorSpace /DeviceGray /BitsPerComponent 8 /Length (\d+) /Filter /FlateDecode >>\nstream\n", _q228i_b)
try:
    _q228i_a = _q228i_z.decompress(_q228i_b[_q228i_m.end():_q228i_m.end() + int(_q228i_m.group(1))]) if _q228i_m else b""
except _q228i_z.error:
    _q228i_a = b""
_q228i_alpha = len(_q228i_a) == 4096 and min(_q228i_a) < 255 and max(_q228i_a) == 255
q228i_ok = _q228i_do and _q228i_rgb and _q228i_alpha and uq228i.get("ok") is True and uq228i.get("steps_done") == uq228i.get("steps_total")
print("Q-228 imagelook", q228i_ok, "do", _q228i_do, "rgb", _q228i_rgb, "alpha", _q228i_alpha, len(_q228i_a), f'{uq228i.get("steps_done")}/{uq228i.get("steps_total")}', file=sys.stderr)
sheets_ok = sheets_ok and q228i_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and q228i_ok")
# QUEUE Q-228: directivelook – Child.SchDoc of the sample draws its directive (Parameter Set, Style Large, Orientation 0)
# as measured, no placeholder, a click inside the circle selects it (ui-script); the Smart PDF page has the circle of
# 120 mil as a closed outline around (168.148, 50.8) mm (radius 1.524 mm) and the 60-mil stem (165.1 .. 166.624, 50.8)
# mm – the reference export of the directive scratch sheet
uq228d = json.load(open(os.path.join(sys.argv[6], "ui_script_directivelook.json")))
_q228d_pp = os.path.join(sys.argv[6], "sample_directivelook", "Project Outputs for Demo", "PDF", "Demo.pdf")
_q228d_l = open(_q228d_pp, "rb").read().split(b"\n") if os.path.exists(_q228d_pp) else []
_q228d_c = [v for v in (_q228n(x, (b"m", b"l", b"h", b"S")) for x in _q228d_l if x.endswith(b" h S")) if len(v) >= 32]
q228d_circle = any(all(abs(((v[k] - 168.148) ** 2 + (v[k + 1] - 50.8) ** 2) ** 0.5 - 1.524) < 0.02 for k in range(0, len(v) - 1, 2)) for v in _q228d_c)
q228d_stem = any(len(v) == 4 and all(abs(a - b) < 0.01 for a, b in zip(v, (165.1, 50.8, 166.624, 50.8))) for v in (_q228n(x, (b"m", b"l", b"S")) for x in _q228d_l if x.endswith(b" l S")))
q228d_ok = q228d_circle and q228d_stem and uq228d.get("ok") is True and uq228d.get("steps_done") == uq228d.get("steps_total")
print("Q-228 directivelook", q228d_ok, "circle", q228d_circle, "stem", q228d_stem, len(_q228d_c), f'{uq228d.get("steps_done")}/{uq228d.get("steps_total")}', file=sys.stderr)
sheets_ok = sheets_ok and q228d_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and q228d_ok")
# QUEUE Q-228: pintextlook – the sample with pin 1 of R1 on Child.SchDoc (Passive, pointing up from the body edge at
# (3000, 3200) mil) showing its name and designator (the patch hits once): no direction symbol, no placeholder
# (ui-script); the Smart PDF page has both texts turned 90 degrees at the measured baselines – designator '1' starts at
# (75.717, 83.312) mm (19 mil left of the line, 80 mil out), name '1' on x 76.987 mm (31 mil right of the line) ending
# 69.5 mil inside the edge (start between 77.5 and 79.515 mm) – the reference export of the pin scratch sheet
uq228t = json.load(open(os.path.join(sys.argv[6], "ui_script_pintextlook.json")))
_q228thits = _q227("patch_pintextlook.txt")
_q228t_pp = os.path.join(sys.argv[6], "sample_pintextlook", "Project Outputs for Demo", "PDF", "Demo.pdf")
_q228t_b = open(_q228t_pp, "rb").read() if os.path.exists(_q228t_pp) else b""
_q228t_m = [_q228n(x.split(b" Tm ")[0].split(b" Tf ")[-1], ()) for x in _q228t_b.split(b"\n") if _pdf_row_text(_q228t_b, x) == "1"]
_q228t_m = [v for v in _q228t_m if len(v) == 6 and abs(v[0]) < 0.001 and v[1] > 0]
q228t_des = any(abs(v[4] - 75.717) < 0.02 and abs(v[5] - 83.312) < 0.02 for v in _q228t_m)
q228t_name = any(abs(v[4] - 76.987) < 0.02 and 77.5 < v[5] < 79.515 for v in _q228t_m)
q228t_ok = _q228thits == "1" and q228t_des and q228t_name and uq228t.get("ok") is True and uq228t.get("steps_done") == uq228t.get("steps_total")
print("Q-228 pintextlook", q228t_ok, "designator", q228t_des, "name", q228t_name, len(_q228t_m), f'{uq228t.get("steps_done")}/{uq228t.get("steps_total")}', "patch hits", _q228thits, file=sys.stderr)
sheets_ok = sheets_ok and q228t_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and q228t_ok")
# QUEUE Q-228: partorderlook – the sample with the Designator R1 and the Comment 10k of R1 on Child.SchDoc moved in front
# of its body rectangle and pins in the file (the patch hits once): no placeholder (ui-script); on the Smart PDF page of
# Child.SchDoc both texts are drawn after the solid body fill (1 1 0.69 rg) – the reference draws a part's Designator and
# Comment after all children of the part (RefEDA Kind 9)
uq228o = json.load(open(os.path.join(sys.argv[6], "ui_script_partorderlook.json")))
_q228ohits = _q227("patch_partorderlook.txt")
_q228o_pp = os.path.join(sys.argv[6], "sample_partorderlook", "Project Outputs for Demo", "PDF", "Demo.pdf")
_q228o_b = open(_q228o_pp, "rb").read() if os.path.exists(_q228o_pp) else b""
_q228o_pg = [x for x in _q228o_b.split(b"endstream") if any(_pdf_row_text(_q228o_b, y) == "R1" for y in x.split(b"\n"))]
_q228o_l = _q228o_pg[0].split(b"\n") if len(_q228o_pg) == 1 else []
_q228o_f = [i for i, x in enumerate(_q228o_l) if x == b"1 1 0.69 rg"]
_q228o_t = [i for i, x in enumerate(_q228o_l) if _pdf_row_text(_q228o_b, x) in ("R1", "10k")]
q228o_order = len(_q228o_f) >= 1 and len(_q228o_t) == 2 and max(_q228o_f) < min(_q228o_t)
q228o_ok = _q228ohits == "1" and q228o_order and uq228o.get("ok") is True and uq228o.get("steps_done") == uq228o.get("steps_total")
print("Q-228 partorderlook", q228o_ok, "order", q228o_order, "fills", _q228o_f, "texts", _q228o_t, f'{uq228o.get("steps_done")}/{uq228o.get("steps_total")}', "patch hits", _q228ohits, file=sys.stderr)
sheets_ok = sheets_ok and q228o_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and q228o_ok")
# QUEUE Q-229 Ph2: tfzoom – the sample Top sheet's Clip to Area note keeps its lines at every zoom (4 drawn, 2 cut or
# hidden below the frame; layout in sheet units, RefEDA Kind 7): the opening zoom and 6 zooms, all checked by the ui-script
uq229z = json.load(open(os.path.join(sys.argv[6], "ui_script_tfzoom.json")))
q229z_ok = uq229z.get("ok") is True and uq229z.get("steps_done") == uq229z.get("steps_total")
print("Q-229 tfzoom", q229z_ok, f'{uq229z.get("steps_done")}/{uq229z.get("steps_total")}', next((x["detail"] for x in uq229z.get("steps", []) if x["path"].startswith("note lines after zoom 6")), ""), file=sys.stderr)
sheets_ok = sheets_ok and q229z_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and q229z_ok")
# QUEUE Q-229 Ph3: tfsharp – window screenshots of the sample note zoomed to about 0.8, 2.4 and 4 px/mil: the stem edge
# of the r goes from < 20 % to > 80 % ink within 1.5 device px (spec F), all checked by the ui-script
uq229s = json.load(open(os.path.join(sys.argv[6], "ui_script_tfsharp.json")))
q229s_ok = uq229s.get("ok") is True and uq229s.get("steps_done") == uq229s.get("steps_total")
print("Q-229 tfsharp", q229s_ok, f'{uq229s.get("steps_done")}/{uq229s.get("steps_total")}', [x["detail"] for x in uq229s.get("steps", []) if x["path"].startswith("screenshot: stem edge")], file=sys.stderr)
sheets_ok = sheets_ok and q229s_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and q229s_ok")
# QUEUE Q-229 Ph4: tfpdf – File › Smart PDF… of the sample: the Top sheet's Clip to Area note lines are written from the
# layout (spec D): "row 2" / "row 4" baselines 2219.9 / 2020.3 mil (± 1.5) on the page, "row 5" / "row 6" (below the
# frame) not written
uq229p = json.load(open(os.path.join(sys.argv[6], "ui_script_tfpdf.json")))
_q229p_pp = os.path.join(sys.argv[6], "sample_tfpdf", "Project Outputs for Demo", "PDF", "Demo.pdf")
_q229p_pdf = open(_q229p_pp, "rb").read() if os.path.exists(_q229p_pp) else b""
def _q229p_base(t):
    for _l in _q229p_pdf.split(b"\n"):
        if _pdf_row_text(_q229p_pdf, _l) == t:
            return float(_l.split(b" Tm ")[0].split()[-1]) / 0.0254
    return None
_q229p_b = [_q229p_base(t) for t in ("row 2", "row 4", "row 5", "row 6")]
q229p_ok = uq229p.get("ok") is True and uq229p.get("steps_done") == uq229p.get("steps_total") and _q229p_b[0] is not None and abs(_q229p_b[0] - 2219.9) <= 1.5 and _q229p_b[1] is not None and abs(_q229p_b[1] - 2020.3) <= 1.5 and _q229p_b[2] is None and _q229p_b[3] is None
print("Q-229 tfpdf", q229p_ok, f'{uq229p.get("steps_done")}/{uq229p.get("steps_total")}', "baselines row 2/4/5/6 mil", _q229p_b, file=sys.stderr)
sheets_ok = sheets_ok and q229p_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and q229p_ok")
# QUEUE Q-227 phase 5b: boardlayers – the sample board with its SIG track moved to the Top Paste layer (layer byte
# patched once): the layer is off by default, View Configuration offers it, switched on it has a layer tab, is drawn and
# the track can be selected, Hide Layer takes it away again (all checked by the ui-script); here: the patch hit once
uq227b = json.load(open(os.path.join(sys.argv[6], "ui_script_boardlayers.json")))
_q227bhits = _q227("patch_boardlayers.txt")
q227b_ok = _q227bhits == "1" and uq227b.get("ok") is True and uq227b.get("steps_done") == uq227b.get("steps_total")
print("Q-227 boardlayers", q227b_ok, uq227b.get("steps_done"), "/", uq227b.get("steps_total"), "patch hits", _q227bhits, file=sys.stderr)
sheets_ok = sheets_ok and q227b_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and q227b_ok")
# QUEUE Q-227 phase 5c: boardundrawn – the sample board with its stored pour fill region damaged (patch hit once): one
# Messages line (placeholder + reader note), one placeholder drawn, the row jumps to it and selects the pour, Repour All
# takes it away (ui-script); the headless --render-inventory: the sample project lists its board (0 silent), the
# patched board 1 placeholder on a polygon pour row + 1 reader note (exit 0), with the test hook silent tracks (exit 3);
# the reports hold numbers and our own kind / layer names only
uq227c = json.load(open(os.path.join(sys.argv[6], "ui_script_boardundrawn.json")))
(_rib, _ribt), (_ribs, _ribst) = _q227("render_inventory_board.json"), _q227("render_inventory_board_silent.json")
_rib_b = (_rib.get("boards") or [{}])[0]
_rib_ph = sorted((r.get("kind"), r.get("placeholder")) for r in _rib_b.get("rows", []) if r.get("placeholder"))
_ribs_tr = sum(r.get("silent", 0) for b in _ribs.get("boards", []) for r in b.get("rows", []) if r.get("kind") == "track")
q227c_inv = [_q227("patch_boardundrawn.txt") == "1", _q227("render_inventory_board_codes.txt") == "0 3",
             len(_ri.get("boards", [])) == 1 and _ri["boards"][0].get("silent") == 0 and _ri["boards"][0].get("objects", 0) > 0 and _ri.get("skipped") == 0,
             _rib.get("ok") is True and _rib.get("documents") == 1 and _rib.get("silent") == 0 and _rib.get("placeholder") == 1 and _rib.get("skipped") == 1
             and _rib_ph == [("polygon pour", 1)],
             _ribs.get("ok") is False and _ribs.get("silent", 0) > 0 and _ribs.get("silent") == _ribs_tr,
             not any(x in t for t in (_ribt, _ribst) for x in ("PcbDoc", "PrjPcb", "sample", "malformed"))]
q227c_ok = q227c_inv == [True] * 6 and uq227c.get("ok") is True and uq227c.get("steps_done") == uq227c.get("steps_total")
print("Q-227 boardundrawn", q227c_ok, q227c_inv, f'{uq227c.get("steps_done")}/{uq227c.get("steps_total")}', file=sys.stderr)
sheets_ok = sheets_ok and q227c_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and q227c_ok")
# tester issue #2 (N-044, D-093 point 5): dpimove – the drag decisions (suggestion kept during a drag across monitors of
# different scale, inside the work area at its end); Linux has no Win32 window: the model desktop answers
udpm = json.load(open(os.path.join(sys.argv[6], "ui_script_dpimove.json")))
_dpm = next((x.get("detail", "") for x in udpm.get("steps", []) if x.get("path", "").startswith("drag with a scale change")), "")
dpimove_ok = udpm.get("ok") is True and udpm.get("steps_done") == udpm.get("steps_total") and "model desktop: drag keeps" in _dpm
print("issue-2 dpimove", dpimove_ok, udpm.get("steps_done"), "/", udpm.get("steps_total"), _dpm[:160], file=sys.stderr)
sheets_ok = sheets_ok and dpimove_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and dpimove_ok")
# QUEUE Q-147 (P-env-0136 + P-shortcuts-0034): q147 – the zoom commands (View menu, Z menu, Ctrl+PgUp, Home,
# Shift+PgUp / PgDn, Fit All Objects) are checked by the ui-script itself against the host's view; nothing is saved
uq147 = json.load(open(os.path.join(sys.argv[6], "ui_script_q147.json")))
q147_ok = uq147.get("ok") is True and uq147.get("steps_done") == uq147.get("steps_total")
print("Q-147 q147", q147_ok, uq147.get("steps_done"), "/", uq147.get("steps_total"), file=sys.stderr)
sheets_ok = sheets_ok and q147_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and q147_ok")
# QUEUE Q-442: prjend – Repair Project File appended one empty section to Old.PrjPcb (it ended with its sheet)
uq442 = json.load(open(os.path.join(sys.argv[6], "ui_script_prjend.json")))
_q442_saved = open(os.path.join(sys.argv[6], "sample_prjend", "Old.PrjPcb"), "rb").read().replace(b"\r\n", b"\n").endswith(b"[Document2]\nDocumentPath=Top.SchDoc\n[Configuration1]\nName=\n")
q442_ok = uq442.get("ok") is True and uq442.get("steps_done") == uq442.get("steps_total") and _q442_saved
print("Q-442 prjend", q442_ok, uq442.get("steps_done"), "/", uq442.get("steps_total"), "saved", _q442_saved, file=sys.stderr)
sheets_ok = sheets_ok and q442_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and q442_ok")
# QUEUE Q-390: netscope – the chosen Net Identifier Scope, Power Port Names and Higher Level Names Take
# Priority and Append Sheet Numbers are one line each in [Design], Allow Ports to Name Nets is off and Allow Single Pin Nets on there; every other line of the project file is as in the fresh sample
uq390 = json.load(open(os.path.join(sys.argv[6], "ui_script_netscope.json")))
_q390 = open(os.path.join(sys.argv[6], "sample_netscope", "Demo.PrjPcb"), "rb").read()
_q390_was = open(os.path.join(sys.argv[6], "sample_fresh", "Demo.PrjPcb"), "rb").read()
_q390_design = _q390.split(b"[Design]\r\n", 1)[-1].split(b"\r\n[")[0].split(b"\r\n")
_q390_saved = [all(x in _q390_design for x in (b"HierarchyMode=1", b"AllowPortNetNames=0", b"PowerPortNamesTakePriority=1", b"NameNetsHierarchically=1", b"AppendSheetNumberToLocalNets=1", b"NetlistSinglePinNets=1")),
               _q390.replace(b"HierarchyMode=1\r\n", b"", 1).replace(b"PowerPortNamesTakePriority=1\r\n", b"", 1).replace(b"NameNetsHierarchically=1\r\n", b"", 1)
               .replace(b"AppendSheetNumberToLocalNets=1\r\n", b"", 1)
               .replace(b"AllowPortNetNames=0", b"AllowPortNetNames=1", 1).replace(b"NetlistSinglePinNets=1", b"NetlistSinglePinNets=0", 1) == _q390_was]
q390_ok = uq390.get("ok") is True and uq390.get("steps_done") == uq390.get("steps_total") and _q390_saved == [True] * 2
print("Q-390 netscope", q390_ok, uq390.get("steps_done"), "/", uq390.get("steps_total"), "saved", _q390_saved, file=sys.stderr)
sheets_ok = sheets_ok and q390_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and q390_ok")
# QUEUE Q-163 (D-080): wslink – a project linked to a Workspace warns on open and before the first save (Cancel saves
# nothing, Save Anyway saves); checked here: the sheet on disk differs from the fresh sample (it was saved) and the
# project file is unchanged (nothing rewrote the mark)
uq163 = json.load(open(os.path.join(sys.argv[6], "ui_script_wslink.json")))
_q163d = os.path.join(sys.argv[6], "sample_wslink")
_q163_saved = open(os.path.join(_q163d, "Top.SchDoc"), "rb").read() != open(os.path.join(sys.argv[6], "sample_fresh", "Top.SchDoc"), "rb").read()
_q163_mark = b"ManagedProjectGUID={0F1E2D3C-4B5A-4978-8796-A5B4C3D2E1F0}" in open(os.path.join(_q163d, "Linked.PrjPcb"), "rb").read()
q163_ok = uq163.get("ok") is True and uq163.get("steps_done") == uq163.get("steps_total") and _q163_saved and _q163_mark
print("Q-163 wslink", q163_ok, uq163.get("steps_done"), "/", uq163.get("steps_total"), "saved", _q163_saved, "mark kept", _q163_mark, file=sys.stderr)
sheets_ok = sheets_ok and q163_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and q163_ok")
# QUEUE R-Q-123 (review S1-1): rq123 – a saved Connection Color set back to Default is saved: the DP_P record of Nets6
# carries no COLOR key, the other nets are untouched
urq123 = json.load(open(os.path.join(sys.argv[6], "ui_script_rq123.json")))
_rq123 = [r for r in _cfb_stream(os.path.join(sys.argv[6], "sample_rq123", "Demo.PcbDoc"), "Nets6/Data").decode("latin1").split("\x00") if "|NAME=" in r]
_rq123_dp = [r for r in _rq123 if (r + "|").find("|NAME=DP_P|") >= 0]
rq123_saved = [len(_rq123_dp), sum("|COLOR=" in r for r in _rq123_dp)]
rq123_ok = rq123_saved == [1, 0] and urq123.get("ok") is True and urq123.get("steps_done") == urq123.get("steps_total")
print("R-Q-123 rq123", rq123_ok, urq123.get("steps_done"), "/", urq123.get("steps_total"), rq123_saved, file=sys.stderr)
sheets_ok = sheets_ok and rq123_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and rq123_ok")
# QUEUE R-Q-124 (review S1-1): rq124 – on a sheet Filter › Apply Filter finds the designator Create Expression wrote
# the expression for (1), and the misspelt Not IsWier is named and matches nothing (every check is a step of the script)
urq124 = json.load(open(os.path.join(sys.argv[6], "ui_script_rq124.json")))
rq124_ok = urq124.get("ok") is True and urq124.get("steps_done") == urq124.get("steps_total")
print("R-Q-124 rq124", rq124_ok, urq124.get("steps_done"), "/", urq124.get("steps_total"), file=sys.stderr)
sheets_ok = sheets_ok and rq124_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and rq124_ok")
# QUEUE R-Q-129 (review S1-1): rq129 – the route whose last arc ends at the free GND pad goes on from the pad centre:
# a saved track (Tracks6, x1 y1 x2 y2 at bytes 13–29 of a record) has an end point at (300,900) mil = (3000000, 9000000)
urq129 = json.load(open(os.path.join(sys.argv[6], "ui_script_rq129.json")))
_rq129_t = _cfb_stream(os.path.join(sys.argv[6], "sample_rq129", "Demo.PcbDoc"), "Tracks6/Data") or b""
_rq129_n, _rq129_i = 0, 0
while _rq129_i + 5 <= len(_rq129_t):
    _rq129_l = _st.unpack("<I", _rq129_t[_rq129_i + 1:_rq129_i + 5])[0]
    _rq129_r = _rq129_t[_rq129_i + 5:_rq129_i + 5 + _rq129_l]
    if len(_rq129_r) >= 29:
        _rq129_c = _st.unpack("<4i", _rq129_r[13:29])
        if (3000000, 9000000) in (_rq129_c[0:2], _rq129_c[2:4]):
            _rq129_n += 1
    _rq129_i += 5 + _rq129_l
rq129_ok = _rq129_n >= 1 and urq129.get("ok") is True and urq129.get("steps_done") == urq129.get("steps_total")
print("R-Q-129 rq129", rq129_ok, urq129.get("steps_done"), "/", urq129.get("steps_total"), "tracks at the pad", _rq129_n, file=sys.stderr)
sheets_ok = sheets_ok and rq129_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and rq129_ok")
# QUEUE Q-142: q142gloss – the staggered pair DP glossed as a pair: in the saved Tracks6 (net u16 at 3, x1 y1 x2 y2 at 13–29,
# 1e-4 mil; DP_P = net 2, DP_N = net 3) every DP track runs along a 45° direction, each member's two free ends are where it
# was drawn (P1 / P2, N1 / the free end 34.5 / 6.6 mm) and the length mismatch is at most 16.57 mil (RefEDA Item 6g)
uq142 = json.load(open(os.path.join(sys.argv[6], "ui_script_q142gloss.json")))
_q142_t = _cfb_stream(os.path.join(sys.argv[6], "sample_q142gloss", "Demo.PcbDoc"), "Tracks6/Data") or b""
_q142_len, _q142_ends, _q142_45, _q142_i = {2: 0.0, 3: 0.0}, {2: {}, 3: {}}, True, 0
while _q142_i + 5 <= len(_q142_t):
    _q142_l = _st.unpack("<I", _q142_t[_q142_i + 1:_q142_i + 5])[0]
    _q142_r = _q142_t[_q142_i + 5:_q142_i + 5 + _q142_l]
    if len(_q142_r) >= 29 and _st.unpack("<H", _q142_r[3:5])[0] in (2, 3):
        _q142_n = _st.unpack("<H", _q142_r[3:5])[0]
        _q142_c = _st.unpack("<4i", _q142_r[13:29])
        _dx, _dy = _q142_c[2] - _q142_c[0], _q142_c[3] - _q142_c[1]
        _q142_len[_q142_n] += (_dx * _dx + _dy * _dy) ** 0.5
        _q142_45 = _q142_45 and (_dx == 0 or _dy == 0 or abs(abs(_dx) - abs(_dy)) <= 2)
        for _p in (_q142_c[0:2], _q142_c[2:4]):
            _q142_ends[_q142_n][_p] = _q142_ends[_q142_n].get(_p, 0) + 1
    _q142_i += 5 + _q142_l
_q142_free = {n: sorted(p for p, c in e.items() if c % 2) for n, e in _q142_ends.items()}
def _q142_at(got, want):
    return len(got) == len(want) and all(abs(g[0] - w[0]) <= 2 and abs(g[1] - w[1]) <= 2 for g, w in zip(got, want))
_q142_mis = abs(_q142_len[2] - _q142_len[3]) / 1e4
q142_ok = (_q142_45 and _q142_at(_q142_free[2], [(2519685, 3228346), (12992126, 3228346)])
           and _q142_at(_q142_free[3], [(2519685, 2598425), (13582677, 2598425)]) and _q142_mis <= 16.57
           and uq142.get("ok") is True and uq142.get("steps_done") == uq142.get("steps_total"))
print("Q-142 q142gloss", q142_ok, uq142.get("steps_done"), "/", uq142.get("steps_total"), "45deg", _q142_45,
      "mismatch mil %.3f" % _q142_mis, "ends", _q142_free, file=sys.stderr)
sheets_ok = sheets_ok and q142_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and q142_ok")
# QUEUE Q-178: q178 – Interactive Routing never lays a track on top of a track of its own net (loops kept): in the saved
# Tracks6 (layer byte 0, net u16 at 3, x1 y1 x2 y2 at 13–29, width at 29, 1e-4 mil) no two tracks of one net and layer
# lie on top of each other (both ends of one inside the other's copper band, overlap over 10 µm = 3937 units) and one
# SIG track goes down from the old track at y 600 mil (one end in its band, the other below 650 mil)
uq178 = json.load(open(os.path.join(sys.argv[6], "ui_script_q178.json")))
_q178_t = _cfb_stream(os.path.join(sys.argv[6], "sample_q178", "Demo.PcbDoc"), "Tracks6/Data") or b""
_q178_r, _q178_i = [], 0
while _q178_i + 5 <= len(_q178_t):
    _q178_l = _st.unpack("<I", _q178_t[_q178_i + 1:_q178_i + 5])[0]
    _q178_b = _q178_t[_q178_i + 5:_q178_i + 5 + _q178_l]
    if len(_q178_b) >= 33:
        _q178_r.append((_q178_b[0], _st.unpack("<H", _q178_b[3:5])[0]) + _st.unpack("<5i", _q178_b[13:33]))
    _q178_i += 5 + _q178_l
def _q178_on_top(p, q):
    ax, ay, bx, by, w = p[2], p[3], p[4], p[5], p[6]
    dx, dy = bx - ax, by - ay
    ln = (dx * dx + dy * dy) ** 0.5
    if ln < 3937:
        return False
    ux, uy = dx / ln, dy / ln
    off = lambda x, y: abs((x - ax) * uy - (y - ay) * ux)
    al = lambda x, y: (x - ax) * ux + (y - ay) * uy
    if off(q[2], q[3]) > w / 2 or off(q[4], q[5]) > w / 2:
        return False
    s0, s1 = al(q[2], q[3]), al(q[4], q[5])
    return min(max(s0, s1), ln) - max(min(s0, s1), 0) > 3937
_q178_stacked = sum(1 for i in range(len(_q178_r)) for j in range(i + 1, len(_q178_r))
                    if _q178_r[i][:2] == _q178_r[j][:2] and _q178_r[i][1] != 0xFFFF
                    and (_q178_on_top(_q178_r[i], _q178_r[j]) or _q178_on_top(_q178_r[j], _q178_r[i])))
_q178_down = sum(1 for t in _q178_r if t[2] == t[4] and min(t[3], t[5]) <= 6050000 and max(t[3], t[5]) > 6500000)
q178_ok = _q178_stacked == 0 and _q178_down == 1 and uq178.get("ok") is True and uq178.get("steps_done") == uq178.get("steps_total")
print("Q-178 q178", q178_ok, uq178.get("steps_done"), "/", uq178.get("steps_total"), "stacked", _q178_stacked, "down", _q178_down, file=sys.stderr)
sheets_ok = sheets_ok and q178_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and q178_ok")
# QUEUE Q-146: viewcfg1 / viewcfg2 – View Configuration (own config folder): run 1 stores "My Configuration 1" with the
# bottom layer #00FF00, Polygons 70 % and the board area background #102030 (view_configurations.json, chosen); run 2
# (a new process) found it again and deleted it – Standard 2D chosen, no own configuration left
uvc1 = json.load(open(os.path.join(sys.argv[6], "ui_script_viewcfg1.json")))
uvc2 = json.load(open(os.path.join(sys.argv[6], "ui_script_viewcfg2.json")))
def _vc_load(name):
    try:
        return json.load(open(os.path.join(sys.argv[6], name)))
    except Exception:
        return {}
_vc1, _vc2 = _vc_load("viewcfg_after1.json"), _vc_load("viewcfg_after2.json")
_vc_mine = (_vc1.get("user") or {}).get("My Configuration 1") or {}
viewcfg_ok = (_vc1.get("active") == "My Configuration 1"
              and (_vc_mine.get("layer_colors") or {}).get("Bottom Layer") == [0, 255, 0]
              and ((_vc_mine.get("objects") or {}).get("Polygons") or {}).get("transparency") == 70
              and (_vc_mine.get("system_colors") or {}).get("Background") == [16, 32, 48]
              and _vc2.get("active") == "Standard 2D" and not _vc2.get("user")
              and all(u.get("ok") is True and u.get("steps_done") == u.get("steps_total") for u in (uvc1, uvc2)))
print("Q-146 viewcfg", viewcfg_ok, uvc1.get("steps_done"), "/", uvc1.get("steps_total"), uvc2.get("steps_done"), "/", uvc2.get("steps_total"), "stored", _vc1.get("active"), _vc2.get("active"), file=sys.stderr)
sheets_ok = sheets_ok and viewcfg_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and viewcfg_ok")
# QUEUE Q-232 ph1: viewcfgtab1 / viewcfgtab2 – View Configuration is a dock tab: run 1 (L, Multi-Layer off = one layer
# less drawn, tab dragged below Properties) stored a layout.json holding the ViewConfiguration tab; run 2 (a new process)
# found it below Properties again
uvt1 = json.load(open(os.path.join(sys.argv[6], "ui_script_viewcfgtab1.json")))
uvt2 = json.load(open(os.path.join(sys.argv[6], "ui_script_viewcfgtab2.json")))
_vt_path = os.path.join(sys.argv[6], "viewcfgtab_layout1.json")
_vt_tab = os.path.exists(_vt_path) and "ViewConfiguration" in open(_vt_path, encoding="utf-8").read()
viewcfgtab_ok = _vt_tab and all(u.get("ok") is True and u.get("steps_done") == u.get("steps_total") for u in (uvt1, uvt2))
print("Q-232 viewcfgtab", viewcfgtab_ok, uvt1.get("steps_done"), "/", uvt1.get("steps_total"), uvt2.get("steps_done"), "/", uvt2.get("steps_total"), "stored tab", _vt_tab, file=sys.stderr)
sheets_ok = sheets_ok and viewcfgtab_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and viewcfgtab_ok")
# QUEUE Q-232 ph2: nativewin – Messages and Child.SchDoc moved into native windows of their own by the tab menu and
# back from inside those windows (two windows, then none); the layout stays valid
unw = json.load(open(os.path.join(sys.argv[6], "ui_script_nativewin.json")))
nativewin_ok = unw.get("ok") is True and unw.get("steps_done") == unw.get("steps_total")
print("Q-232 nativewin", nativewin_ok, unw.get("steps_done"), "/", unw.get("steps_total"), file=sys.stderr)
sheets_ok = sheets_ok and nativewin_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and nativewin_ok")
# QUEUE Q-232 ph3: winlayout1 / winlayout2 – layout version 2: run 1 moved Messages + View Configuration into one native
# window (700 x 500) and stored a layout.json version 2 holding that window; run 2 (a new process) found the window with
# both tabs and the size, F4 hid and showed it, View › Reset Layout closed it
uwl1 = json.load(open(os.path.join(sys.argv[6], "ui_script_winlayout1.json")))
uwl2 = json.load(open(os.path.join(sys.argv[6], "ui_script_winlayout2.json")))
_wl_path = os.path.join(sys.argv[6], "winlayout_layout1.json")
try:
    _wl = json.load(open(_wl_path, encoding="utf-8"))
    _wl_v2 = _wl.get("version") == 2 and len(_wl.get("windows") or []) == 1 and "ViewConfiguration" in json.dumps(_wl.get("windows"))
except (OSError, ValueError):
    _wl_v2 = False
winlayout_ok = _wl_v2 and all(u.get("ok") is True and u.get("steps_done") == u.get("steps_total") for u in (uwl1, uwl2))
print("Q-232 winlayout", winlayout_ok, uwl1.get("steps_done"), "/", uwl1.get("steps_total"), uwl2.get("steps_done"), "/", uwl2.get("steps_total"), "stored v2 window", _wl_v2, file=sys.stderr)
sheets_ok = sheets_ok and winlayout_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and winlayout_ok")
# QUEUE Q-232 ph4: toolwin – Preferences, the rules editor and Find Similar Objects opened as native tool windows (one
# more each, own tree), one existing check in each, closed by Esc and by ×; Save Changes stayed in the main window
utw = json.load(open(os.path.join(sys.argv[6], "ui_script_toolwin.json")))
toolwin_ok = utw.get("ok") is True and utw.get("steps_done") == utw.get("steps_total")
print("Q-232 toolwin", toolwin_ok, utw.get("steps_done"), "/", utw.get("steps_total"), file=sys.stderr)
sheets_ok = sheets_ok and toolwin_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and toolwin_ok")
# toolwinsize – native tool windows keep their size and their buttons (Place Part after OK, Annotate and its change order)
utws = json.load(open(os.path.join(sys.argv[6], "ui_script_toolwinsize.json")))
toolwinsize_ok = utws.get("ok") is True and utws.get("steps_done") == utws.get("steps_total")
print("toolwinsize", toolwinsize_ok, utws.get("steps_done"), "/", utws.get("steps_total"), file=sys.stderr)
sheets_ok = sheets_ok and toolwinsize_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and toolwinsize_ok")
# QUEUE Q-216 ph2: hlnew – a harness library made in the installed app by keyboard (File › New › Harness Library…,
# four rows, Ctrl+S, Undo of a further row, Esc in a cell, Ctrl+F4, reopened): Syn.TrHlib in the sample folder equals the
# expected text once its 9 IDs (library, 4 rows, the family in 3 rows, the contact in the housing) are masked (sha256)
uhl = json.load(open(os.path.join(sys.argv[6], "ui_script_hlnew.json")))
_hl_path = os.path.join(sys.argv[6], "sample_hlnew", "Syn.TrHlib")
_hl_text = open(_hl_path, "rb").read().decode("utf-8", "replace") if os.path.exists(_hl_path) else ""
_hl_ids = len(_re.findall(r'"(?:hlb|fam|hsg|ctc|bmp)_[0-9a-f]{32}"', _hl_text))
_hl_masked = _re.sub(r'"(hlb|fam|hsg|ctc|bmp)_[0-9a-f]{32}"', lambda m: '"' + m.group(1) + '_*"', _hl_text)
import hashlib as _hl_hash
_hl_same = _hl_hash.sha256(_hl_masked.encode("utf-8")).hexdigest() == "398868b3605334b5d2886072358fd788cc3fd2f5b5c3a496cb6ffaf336c638f7"
hlnew_ok = _hl_ids == 9 and _hl_same and uhl.get("ok") is True and uhl.get("steps_done") == uhl.get("steps_total")
print("Q-216 hlnew", hlnew_ok, uhl.get("steps_done"), "/", uhl.get("steps_total"), "ids", _hl_ids, "same text", _hl_same, file=sys.stderr)
sheets_ok = sheets_ok and hlnew_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and hlnew_ok")
# QUEUE Q-257: hlmenu – the menus of a focused harness library tab in the installed app (Edit › Undo / Redo Add Family,
# File › Save, File › Save All with no project open, both disabled afterwards): Men.TrHlib holds the families SYN-M1, SYN-M2
uhm2 = json.load(open(os.path.join(sys.argv[6], "ui_script_hlmenu.json")))
_hmn_path = os.path.join(sys.argv[6], "sample_hlmenu", "Men.TrHlib")
try:
    _hmn_fams = sorted(f.get("name") for f in json.load(open(_hmn_path, encoding="utf-8")).get("families", []))
except Exception:
    _hmn_fams = None
hlmenu_ok = _hmn_fams == ["SYN-M1", "SYN-M2"] and uhm2.get("ok") is True and uhm2.get("steps_done") == uhm2.get("steps_total")
print("Q-257 hlmenu", hlmenu_ok, uhm2.get("steps_done"), "/", uhm2.get("steps_total"), "families", _hmn_fams, file=sys.stderr)
sheets_ok = sheets_ok and hlmenu_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and hlmenu_ok")
# QUEUE Q-351: freeclose – an assembly and a harness library close from Projects › Free Documents and by Window › Close
# All (saved: one board, the family SYN-F1; the sheet answered with Don't Save keeps its note); folderclose – Close All
# of the panel's folders (the library answered with Don't Save has no family)
def _fc_json(*path):
    try:
        return json.load(open(os.path.join(sys.argv[6], *path), encoding="utf-8"))
    except Exception:
        return {}
ufrc = _fc_json("ui_script_freeclose.json")
ufoc = _fc_json("ui_script_folderclose.json")
_fc_boards = len(_fc_json("sample_freeclose", "Sys", "Sys.TrMbd").get("boards", []))
_fc_fams = [f.get("name") for f in _fc_json("sample_freeclose", "Loose.TrHlib").get("families", [])]
_fc_rec = next((r for r in open(os.path.join(sys.argv[6], "sample_freeclose", "Child.SchDoc"), "rb").read().split(b"|RECORD=28|")[1:2]), b"").split(b"\x00")[0]
freeclose_ok = _fc_boards == 1 and _fc_fams == ["SYN-F1"] and b"Location.X=600" in _fc_rec and ufrc.get("ok") is True and ufrc.get("steps_done") == ufrc.get("steps_total")
_fo_lib = _fc_json("sample_folderclose", "Loose.TrHlib")
folderclose_ok = _fo_lib != {} and not _fo_lib.get("families") and ufoc.get("ok") is True and ufoc.get("steps_done") == ufoc.get("steps_total")
print("Q-351 freeclose", freeclose_ok, ufrc.get("steps_done"), "/", ufrc.get("steps_total"), "boards", _fc_boards, "families", _fc_fams, "folderclose", folderclose_ok, ufoc.get("steps_done"), "/", ufoc.get("steps_total"), file=sys.stderr)
sheets_ok = sheets_ok and freeclose_ok and folderclose_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and freeclose_ok and folderclose_ok")
# QUEUE Q-216 ph3: hlmate – Tools › Preferences… › Harness Libraries gets the sample Syn.TrHlib (path field, Add Library,
# OK); on the synthetic KiCad board J1 (MPN SYN-B2) shows its family and the verified / suggested housings in Properties,
# J2 (MPN in no table) "unknown family"; the board file is only read (sha256 of the fixture text as this script writes it,
# LF line ends; install_test.ps1 writes CRLF and checks that text's hash)
uhm = json.load(open(os.path.join(sys.argv[6], "ui_script_hlmate.json")))
_hm_pcb = os.path.join(sys.argv[6], "sample_hlmate", "demo.kicad_pcb")
_hm_same = os.path.exists(_hm_pcb) and _hl_hash.sha256(open(_hm_pcb, "rb").read()).hexdigest() == "836f26096336650affc725629d02f3171c33f5690d3d29d938d460f774c8123d"
hlmate_ok = _hm_same and uhm.get("ok") is True and uhm.get("steps_done") == uhm.get("steps_total")
print("Q-216 hlmate", hlmate_ok, uhm.get("steps_done"), "/", uhm.get("steps_total"), "board unchanged", _hm_same, file=sys.stderr)
sheets_ok = sheets_ok and hlmate_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and hlmate_ok")
# QUEUE Q-215 ph2: mbnew – a multi-board assembly made in the installed app (File › New › Project… › Multi-board, Assembly ›
# Add Board Project… twice with the synthetic KiCad project, Undo / Redo of the second board, File › Save, Ctrl+F4,
# reopened): Sys/Sys.TrMbd equals the expected text once its 3 IDs (assembly, two boards) are masked and the two
# designators MB1 / MB2 (rows are written in ID order) are read as a set; no .PrjMbd is written; the board project files
# are only read (sha256 of the fixture texts as this script writes them, LF line ends; install_test.ps1 writes CRLF)
umb = json.load(open(os.path.join(sys.argv[6], "ui_script_mbnew.json")))
_mb_dir = os.path.join(sys.argv[6], "sample_mbnew")
_mb_path = os.path.join(_mb_dir, "Sys", "Sys.TrMbd")
_mb_text = open(_mb_path, "rb").read().decode("utf-8", "replace") if os.path.exists(_mb_path) else ""
_mb_ids = _re.findall(r'"((?:asm|brd)_[0-9a-f]{32})"', _mb_text)
_mb_des = sorted(_re.findall(r'"designator": "([^"]*)"', _mb_text))
_mb_masked = _re.sub(r'"(asm|brd)_[0-9a-f]{32}"', lambda m: '"' + m.group(1) + '_*"', _mb_text)
_mb_masked = _re.sub(r'"designator": "MB[12]"', '"designator": "MB?"', _mb_masked)
_mb_same = _hl_hash.sha256(_mb_masked.encode("utf-8")).hexdigest() == "f5363a24356719b8cb7dc8cae306b74931c57c8d9d0c3e2c989bfec9e3438612"
_mb_sha = lambda n: _hl_hash.sha256(open(os.path.join(_mb_dir, n), "rb").read()).hexdigest() if os.path.exists(os.path.join(_mb_dir, n)) else ""
_mb_read_only = (_mb_sha("demo.kicad_pro") == "3e1477ed63129b0b3b93e6e5f6f297863fbf7f3f9a361b2ada28be73223f5098"
                 and _mb_sha("demo.kicad_pcb") == "836f26096336650affc725629d02f3171c33f5690d3d29d938d460f774c8123d")
_mb_no_orig = not os.path.exists(os.path.join(_mb_dir, "Sys", "Sys.PrjMbd"))
mbnew_ok = (len(_mb_ids) == 3 and len(set(_mb_ids)) == 3 and _mb_des == ["MB1", "MB2"] and _mb_same and _mb_read_only
            and _mb_no_orig and umb.get("ok") is True and umb.get("steps_done") == umb.get("steps_total"))
print("Q-215 mbnew", mbnew_ok, umb.get("steps_done"), "/", umb.get("steps_total"), "ids", len(_mb_ids), "designators", _mb_des, "same text", _mb_same, "boards unchanged", _mb_read_only, file=sys.stderr)
sheets_ok = sheets_ok and mbnew_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and mbnew_ok")
# QUEUE Q-297: mbbrowse – Add Board Project without typing: the open / recent KiCad project added with ONE click on its
# row, Browse… in a ui-script off with the reason, File › Save: Sys/Sys.TrMbd holds exactly one board MB1 on
# demo.kicad_pro (one board ID), the board project files are only read (same fixture texts as mbnew)
umbb = json.load(open(os.path.join(sys.argv[6], "ui_script_mbbrowse.json")))
_mbb_dir = os.path.join(sys.argv[6], "sample_mbbrowse")
_mbb_path = os.path.join(_mbb_dir, "Sys", "Sys.TrMbd")
_mbb_text = open(_mbb_path, "rb").read().decode("utf-8", "replace") if os.path.exists(_mbb_path) else ""
_mbb_brd = _re.findall(r'"brd_[0-9a-f]{32}"', _mbb_text)
_mbb_des = _re.findall(r'"designator": "([^"]*)"', _mbb_text)
_mbb_sha = lambda n: _hl_hash.sha256(open(os.path.join(_mbb_dir, n), "rb").read()).hexdigest() if os.path.exists(os.path.join(_mbb_dir, n)) else ""
_mbb_read_only = (_mbb_sha("demo.kicad_pro") == "3e1477ed63129b0b3b93e6e5f6f297863fbf7f3f9a361b2ada28be73223f5098"
                  and _mbb_sha("demo.kicad_pcb") == "836f26096336650affc725629d02f3171c33f5690d3d29d938d460f774c8123d")
mbbrowse_ok = (len(_mbb_brd) == 1 and _mbb_des == ["MB1"] and "demo.kicad_pro" in _mbb_text and _mbb_read_only
               and umbb.get("ok") is True and umbb.get("steps_done") == umbb.get("steps_total"))
print("Q-297 mbbrowse", mbbrowse_ok, umbb.get("steps_done"), "/", umbb.get("steps_total"), "boards", len(_mbb_brd), "designators", _mbb_des, "boards unchanged", _mbb_read_only, file=sys.stderr)
sheets_ok = sheets_ok and mbbrowse_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and mbbrowse_ok")
# QUEUE Q-294: mbmenu – a multi-board assembly found without the manual: Start page › Create Assembly… (window locked to
# an assembly), Ctrl+F4, File › Open Multi-board Assembly… (window, Browse… off in a ui-script) reopens it, File › New ›
# Multi-board Assembly… shows the same window: Sys/Sys.TrMbd is an empty assembly named Sys, no Sys.PrjMbd
umm = json.load(open(os.path.join(sys.argv[6], "ui_script_mbmenu.json")))
_mm_dir = os.path.join(sys.argv[6], "sample_mbmenu", "Sys")
_mm_path = os.path.join(_mm_dir, "Sys.TrMbd")
_mm_text = open(_mm_path, "rb").read().decode("utf-8", "replace") if os.path.exists(_mm_path) else ""
_mm_ok_text = ('"format": "tracetium-assembly"' in _mm_text and '"name": "Sys"' in _mm_text
               and len(_re.findall(r'"brd_[0-9a-f]{32}"', _mm_text)) == 0)
_mm_no_orig = not os.path.exists(os.path.join(_mm_dir, "Sys.PrjMbd"))
mbmenu_ok = (_mm_ok_text and _mm_no_orig and umm.get("ok") is True and umm.get("steps_done") == umm.get("steps_total"))
print("Q-294 mbmenu", mbmenu_ok, umm.get("steps_done"), "/", umm.get("steps_total"), "empty assembly Sys", _mm_ok_text, "no PrjMbd", _mm_no_orig, file=sys.stderr)
sheets_ok = sheets_ok and mbmenu_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and mbmenu_ok")
# mbstart – a new user's first multi-board assembly: the quick guide, + Import Connectors… with the likely connectors
# ticked and the reason beside each, Open Board Project from the Boards table and from a block (asserted by the script):
# First/First.TrMbd holds the two boards and the three connectors that were ticked, the screenshot is a PNG file, the
# four board project files are only read (the fixture texts of mbconnect, LF line ends; install_test.ps1 writes CRLF)
ums = json.load(open(os.path.join(sys.argv[6], "ui_script_mbstart.json")))
_ms_dir = os.path.join(sys.argv[6], "sample_mbstart")
_ms_path = os.path.join(_ms_dir, "First", "First.TrMbd")
try:
    _ms = json.loads(open(_ms_path, "rb").read().decode("utf-8", "replace")) if os.path.exists(_ms_path) else {}
except ValueError:
    _ms = {}
_ms_brd = {b.get("id"): b.get("designator") for b in _ms.get("boards", [])}
_ms_cons = sorted(f'{_ms_brd.get(c.get("board"), "?")}:{c.get("designator")}' for c in _ms.get("connectors", []))
_ms_file = sorted(_ms_brd.values()) == ["MB1", "MB2"] and _ms_cons == ["MB1:J1", "MB2:J1", "MB2:J2"]
_ms_png = open(os.path.join(_ms_dir, "mbstart.png"), "rb").read() if os.path.exists(os.path.join(_ms_dir, "mbstart.png")) else b""
_ms_shot = _ms_png[:8] == b"\x89PNG\r\n\x1a\n" and len(_ms_png) > 5000
_ms_want = {"main.kicad_pro": "717c7d586c05fd7bcd3db91f41c7f528ab695b14020a5565a0b5e32b74bbc858",
            "main.kicad_pcb": "396d29ab186399218a19fe29d599aea7e27cbba276fb67a982d3cb1fe6da31d6",
            "psu.kicad_pro": "3c2297e11d1f78217219e7bb4577484dc63e198c44ae4efae1c9de109ed7e1e6",
            "psu.kicad_pcb": "085843255ce6eb0bf0c6beb803fdd4d4f67bc806c77d3a997ba5953a2e26ef67"}
_ms_sha = lambda n: _hl_hash.sha256(open(os.path.join(_ms_dir, n), "rb").read()).hexdigest() if os.path.exists(os.path.join(_ms_dir, n)) else ""
_ms_read_only = all(_ms_sha(n) == v for n, v in _ms_want.items())
mbstart_ok = (_ms_file and _ms_shot and _ms_read_only and ums.get("ok") is True and ums.get("steps_done") == ums.get("steps_total"))
print("mbstart", mbstart_ok, ums.get("steps_done"), "/", ums.get("steps_total"), "connectors", _ms_cons, "file", _ms_file, "screenshot", _ms_shot, "boards unchanged", _ms_read_only, file=sys.stderr)
sheets_ok = sheets_ok and mbstart_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and mbstart_ok")
# QUEUE Q-215 ph3: mbconnect – connectors and a Direct connection made in the installed app (Assembly › Import
# Connectors… on the synthetic projects main / psu, click MB1:J1 + Ctrl+click MB2:J1, Assembly › Connect Direct, the Pin B
# pick lists cross pins 1 and 2, File › Save, Ctrl+F4, reopened – the script reads the same pairs from the pick lists):
# Sys/Sys.TrMbd is read with its IDs resolved to names (the lists are written in ID order, IDs are random): two boards,
# the two connector references with the source keys (footprint paths as the reader stores them) and pins of the board
# files, one direct connection MB1:J1 – MB2:J1
# with the pin map 1-2, 2-1, 3-3; every ID has its form and is used once; the four board project files are only read
# (sha256 of the fixture texts as this script writes them, LF line ends; install_test.ps1 writes CRLF)
umc = json.load(open(os.path.join(sys.argv[6], "ui_script_mbconnect.json")))
_mc_dir = os.path.join(sys.argv[6], "sample_mbconnect")
_mc_path = os.path.join(_mc_dir, "Sys", "Sys.TrMbd")
_mc_text = open(_mc_path, "rb").read().decode("utf-8", "replace") if os.path.exists(_mc_path) else ""
try:
    _mc = json.loads(_mc_text)
except ValueError:
    _mc = {}
_mc_brd = {b.get("id"): b.get("designator") for b in _mc.get("boards", [])}
_mc_end = {c.get("id"): f'{_mc_brd.get(c.get("board"), "?")}:{c.get("designator")}' for c in _mc.get("connectors", [])}
_mc_boards = sorted([b.get("designator"), b.get("project"), b.get("board")] for b in _mc.get("boards", []))
_mc_cons = sorted([_mc_end.get(c.get("id")), c.get("source_key"), c.get("pins")] for c in _mc.get("connectors", []))
_mc_cnx = [[n.get("kind"), _mc_end.get(n.get("a"), "?"), _mc_end.get(n.get("b"), "?"), n.get("pin_map")] for n in _mc.get("connections", [])]
_mc_ids = _re.findall(r'"id": "((?:asm|brd|con|cnx)_[0-9a-f]{32})"', _mc_text)
_mc_file = (_mc_boards == [["MB1", "../main.kicad_pro", "main.kicad_pcb"], ["MB2", "../psu.kicad_pro", "psu.kicad_pcb"]]
            and _mc_cons == [["MB1:J1", "\\a1", ["1", "2", "3"]], ["MB2:J1", "\\b1", ["1", "2", "3"]]]
            and _mc_cnx == [["direct", "MB1:J1", "MB2:J1", [["1", "2"], ["2", "1"], ["3", "3"]]]]
            and len(_mc_ids) == 6 and len(set(_mc_ids)) == 6)
_mc_sha = lambda n: _hl_hash.sha256(open(os.path.join(_mc_dir, n), "rb").read()).hexdigest() if os.path.exists(os.path.join(_mc_dir, n)) else ""
_mc_read_only = (_mc_sha("main.kicad_pro") == "717c7d586c05fd7bcd3db91f41c7f528ab695b14020a5565a0b5e32b74bbc858"
                 and _mc_sha("main.kicad_pcb") == "396d29ab186399218a19fe29d599aea7e27cbba276fb67a982d3cb1fe6da31d6"
                 and _mc_sha("psu.kicad_pro") == "3c2297e11d1f78217219e7bb4577484dc63e198c44ae4efae1c9de109ed7e1e6"
                 and _mc_sha("psu.kicad_pcb") == "085843255ce6eb0bf0c6beb803fdd4d4f67bc806c77d3a997ba5953a2e26ef67")
mbconnect_ok = (_mc_file and _mc_read_only and umc.get("ok") is True and umc.get("steps_done") == umc.get("steps_total"))
print("Q-215 mbconnect", mbconnect_ok, umc.get("steps_done"), "/", umc.get("steps_total"), "connectors", [c[0] for c in _mc_cons], "connections", [[n[1], n[2], n[3]] for n in _mc_cnx], "ids", len(_mc_ids), "file", _mc_file, "boards unchanged", _mc_read_only, file=sys.stderr)
sheets_ok = sheets_ok and mbconnect_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and mbconnect_ok")
# kicad3d – the component models a KiCad board names, in its 3D view: the script reads "2 bodies", "1 bottom bodies" and
# the part whose model file is not there; here: the screenshot of the board with its models is a PNG file and the board
# files are only read (sha256 of the fixture texts as this script writes them; install_test.ps1 writes CRLF); File ›
# Export › STEP 3D… wrote the board, U1 and U2
uk3 = json.load(open(os.path.join(sys.argv[6], "ui_script_kicad3d.json")))
_k3_dir = os.path.join(sys.argv[6], "sample_kicad3d")
_k3_bytes = lambda n: open(os.path.join(_k3_dir, n), "rb").read() if os.path.exists(os.path.join(_k3_dir, n)) else b""
_k3_png = _k3_bytes("kicad3d.png")
_k3_shot = _k3_png[:8] == b"\x89PNG\r\n\x1a\n" and len(_k3_png) > 5000
_k3_read_only = (_hl_hash.sha256(_k3_bytes("models.kicad_pcb")).hexdigest() == "e9cabf42dec1440aef45ddbafa12dcda5a31927a6008ffa8169301368ee2862d"
                 and _hl_hash.sha256(_k3_bytes("models.kicad_pro")).hexdigest() == "d4f285b5747e0f64b14d8204ff293181362dad96bc0289f16502f043575ba526")
_k3_step = _k3_bytes(os.path.join("Project Outputs for models", "STEP", "models.step"))
_k3_parts = _k3_step.count(b"=NEXT_ASSEMBLY_USAGE_OCCURRENCE(") == 3 and b"'U1'" in _k3_step and b"'U2'" in _k3_step and b"'U3'" not in _k3_step
kicad3d_ok = _k3_shot and _k3_read_only and _k3_parts and uk3.get("ok") is True and uk3.get("steps_done") == uk3.get("steps_total")
sheets_ok = sheets_ok and kicad3d_ok
note_sheets("install_test.sh kicad3d_ok")
print("kicad3d", kicad3d_ok, uk3.get("steps_done"), "/", uk3.get("steps_total"), "screenshot", _k3_shot, len(_k3_png), "board unchanged", _k3_read_only, "STEP parts", _k3_parts, file=sys.stderr)
# QUEUE Q-215 ph4: mbcheck – Check Assembly in the installed app on the prepared assembly Nine.TrMbd (fixtures: boards
# MB1 = main, MB2 = psu, MB3 = a board project that is not there; six connector references, two direct connections).
# The script opens it with File › Open Project by Path…, presses the tab's Check Assembly button and reads from Messages
# the summary line (7 errors, 1 warning, 1 info – 3 boards, 2 connections, 3 system nets) and, with F3, one row of each of
# the nine finding kinds; the jumps show the pin map of the finding's connection and the System Nets list. Here: the
# check wrote nothing – the five fixture files are byte-identical (sha256 of the texts as this script writes them, LF
# line ends; install_test.ps1 writes CRLF) and the sample folder holds no other file
umk = json.load(open(os.path.join(sys.argv[6], "ui_script_mbcheck.json")))
_mk_dir = os.path.join(sys.argv[6], "sample_mbcheck")
_mk_want = {"main.kicad_pro": "717c7d586c05fd7bcd3db91f41c7f528ab695b14020a5565a0b5e32b74bbc858",
            "main.kicad_pcb": "2102cf10178b7577ddcdc652b62f952e9c12cf072dea0df6a608b44f9050a664",
            "psu.kicad_pro": "3c2297e11d1f78217219e7bb4577484dc63e198c44ae4efae1c9de109ed7e1e6",
            "psu.kicad_pcb": "6540e0a3e921bc190e05cfc2426cb1421fd2d3ad8a8e1e45ed40ad21379a8aa1",
            "Nine.TrMbd": "e619d93ecccf11e677df758a76232d80df682b379334dc036ce86719e364d438"}
_mk_sha = lambda n: _hl_hash.sha256(open(os.path.join(_mk_dir, n), "rb").read()).hexdigest() if os.path.exists(os.path.join(_mk_dir, n)) else ""
_mk_read_only = all(_mk_sha(n) == h for n, h in _mk_want.items())
_mk_files = sorted(os.listdir(_mk_dir)) if os.path.isdir(_mk_dir) else []
_mk_only = _mk_files == sorted(_mk_want)
mbcheck_ok = (_mk_read_only and _mk_only and umk.get("ok") is True and umk.get("steps_done") == umk.get("steps_total"))
print("Q-215 mbcheck", mbcheck_ok, umk.get("steps_done"), "/", umk.get("steps_total"), "files unchanged", _mk_read_only, "no other file", _mk_only, _mk_files, file=sys.stderr)
sheets_ok = sheets_ok and mbcheck_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and mbcheck_ok")
# QUEUE Q-215 ph4b: mbblock – the block view of a multi-board assembly in the installed app (File › New › Multi-board
# Assembly… Blk, the empty view's + Add Board Project… and Assembly › Add Board Project… on the synthetic projects main /
# psu, right-click the block MB2 › Import Connectors…, the port MB1:J1 DRAGGED onto the port MB2:J2 = Connect Direct, a
# drop on the connected port refused, Check Assembly → check marks beside both ports, a click on a mark → its Messages
# row, System Nets › MB1:GND highlighted, screenshot, ArrowRight moves the block MB2 one grid step, File › Save – all
# asserted by the script; Edit › Undo Connect after the first drop removes the connection and the drag is repeated;
# after the save the tab is closed, the file opened again by path and ArrowRight moves MB2 one more step, File › Save). Here: Blk/Blk.TrMbd read with its IDs resolved to names – two boards with their block places
# (10 pm units: the first move stores the automatic place of MB1 [0, 0] too; MB2 = 50.8 mm + two 2.54 mm grid steps – the
# second from the place the REOPENED assembly shows, so a place lost on reopening gives 53.34 mm and fails),
# three connector references, ONE direct connection MB1:J1 – MB2:J2 with the default pin map 1-1, 2-2 (the refused
# drop made none); the screenshot mbblock.png is a PNG file; the four board project files are only read (same fixture
# texts as mbconnect, LF line ends; install_test.ps1 writes CRLF)
umq = json.load(open(os.path.join(sys.argv[6], "ui_script_mbblock.json")))
_mq_dir = os.path.join(sys.argv[6], "sample_mbblock")
_mq_path = os.path.join(_mq_dir, "Blk", "Blk.TrMbd")
_mq_text = open(_mq_path, "rb").read().decode("utf-8", "replace") if os.path.exists(_mq_path) else ""
try:
    _mq = json.loads(_mq_text)
except ValueError:
    _mq = {}
_mq_brd = {b.get("id"): b.get("designator") for b in _mq.get("boards", [])}
_mq_end = {c.get("id"): f'{_mq_brd.get(c.get("board"), "?")}:{c.get("designator")}' for c in _mq.get("connectors", [])}
_mq_boards = sorted([b.get("designator"), b.get("project"), b.get("board"), b.get("block")] for b in _mq.get("boards", []))
_mq_cons = sorted([_mq_end.get(c.get("id")), c.get("pins")] for c in _mq.get("connectors", []))
_mq_cnx = [[n.get("kind"), _mq_end.get(n.get("a"), "?"), _mq_end.get(n.get("b"), "?"), n.get("pin_map")] for n in _mq.get("connections", [])]
_mq_file = (_mq_boards == [["MB1", "../main.kicad_pro", "main.kicad_pcb", [0, 0]], ["MB2", "../psu.kicad_pro", "psu.kicad_pcb", [5588000000, 0]]]
            and _mq_cons == [["MB1:J1", ["1", "2", "3"]], ["MB2:J1", ["1", "2", "3"]], ["MB2:J2", ["1", "2"]]]
            and _mq_cnx == [["direct", "MB1:J1", "MB2:J2", [["1", "1"], ["2", "2"]]]])
_mq_png_path = os.path.join(_mq_dir, "mbblock.png")
_mq_png = open(_mq_png_path, "rb").read() if os.path.exists(_mq_png_path) else b""
_mq_shot = _mq_png[:8] == b"\x89PNG\r\n\x1a\n" and len(_mq_png) > 5000
_mq_want = {"main.kicad_pro": "717c7d586c05fd7bcd3db91f41c7f528ab695b14020a5565a0b5e32b74bbc858",
            "main.kicad_pcb": "396d29ab186399218a19fe29d599aea7e27cbba276fb67a982d3cb1fe6da31d6",
            "psu.kicad_pro": "3c2297e11d1f78217219e7bb4577484dc63e198c44ae4efae1c9de109ed7e1e6",
            "psu.kicad_pcb": "085843255ce6eb0bf0c6beb803fdd4d4f67bc806c77d3a997ba5953a2e26ef67"}
_mq_sha = lambda n: _hl_hash.sha256(open(os.path.join(_mq_dir, n), "rb").read()).hexdigest() if os.path.exists(os.path.join(_mq_dir, n)) else ""
_mq_read_only = all(_mq_sha(n) == v for n, v in _mq_want.items())
mbblock_ok = (_mq_file and _mq_shot and _mq_read_only and umq.get("ok") is True and umq.get("steps_done") == umq.get("steps_total"))
print("Q-215 mbblock", mbblock_ok, umq.get("steps_done"), "/", umq.get("steps_total"), "blocks", [[b[0], b[3]] for b in _mq_boards], "connectors", [c[0] for c in _mq_cons], "connections", [[n[1], n[2], n[3]] for n in _mq_cnx], "file", _mq_file, "screenshot", _mq_shot, len(_mq_png), "boards unchanged", _mq_read_only, file=sys.stderr)
sheets_ok = sheets_ok and mbblock_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and mbblock_ok")
# QUEUE Q-215 ph5: mb3d – the 3D view of a multi-board assembly in the installed app (File › New › Multi-board
# Assembly… Stack, the boards main / psu added, Show: 3D reads out two boards and the bounds of the files, Properties ›
# Placement Z = 20 and Rotate +90° about X twice move the bounds as computed, Ctrl+Z takes the last quarter turn back
# and the button makes it again, screenshot, File › Save, the tab closed and the file opened again by path shows the
# same bounds, the keys 2 and 3 and View › Block View / 3D switch the views (Q-525) – all asserted by the script).
# Here: Stack/Stack.TrMbd read – MB1 not placed (origin 0, the unit
# rotation, top side up), MB2 at [0, 0, 20 mm] (10 pm units) turned half a turn about X (rotation rows in 1e-9:
# X kept, Y and Z negated) with the bottom side up; the screenshot mb3d.png is a PNG file; the four board project
# files are only read (the fixture texts of mbblock)
um3 = json.load(open(os.path.join(sys.argv[6], "ui_script_mb3d.json")))
_m3_dir = os.path.join(sys.argv[6], "sample_mb3d")
_m3_path = os.path.join(_m3_dir, "Stack", "Stack.TrMbd")
_m3_text = open(_m3_path, "rb").read().decode("utf-8", "replace") if os.path.exists(_m3_path) else ""
try:
    _m3 = json.loads(_m3_text)
except ValueError:
    _m3 = {}
_m3_boards = sorted([b.get("designator"), b.get("project"), b.get("board"), (b.get("transform") or {}).get("origin"), (b.get("transform") or {}).get("rotation"), b.get("side_up")] for b in _m3.get("boards", []))
_m3_one = 1000000000
_m3_file = _m3_boards == [["MB1", "../main.kicad_pro", "main.kicad_pcb", [0, 0, 0], [[_m3_one, 0, 0], [0, _m3_one, 0], [0, 0, _m3_one]], "top"],
                          ["MB2", "../psu.kicad_pro", "psu.kicad_pcb", [0, 0, 2000000000], [[_m3_one, 0, 0], [0, -_m3_one, 0], [0, 0, -_m3_one]], "bottom"]]
_m3_png_path = os.path.join(_m3_dir, "mb3d.png")
_m3_png = open(_m3_png_path, "rb").read() if os.path.exists(_m3_png_path) else b""
_m3_shot = _m3_png[:8] == b"\x89PNG\r\n\x1a\n" and len(_m3_png) > 5000
_m3_sha = lambda n: _hl_hash.sha256(open(os.path.join(_m3_dir, n), "rb").read()).hexdigest() if os.path.exists(os.path.join(_m3_dir, n)) else ""
_m3_read_only = all(_m3_sha(n) == v for n, v in _mq_want.items())
# Export STEP: both boards as named sub-assemblies of Stack, MB2 placed at Z 20
_m3_step_path = os.path.join(_m3_dir, "Stack", "Project Outputs for Stack", "STEP", "Stack.step")
_m3_step_text = open(_m3_step_path, encoding="utf-8").read() if os.path.exists(_m3_step_path) else ""
_m3_step = (all(t in _m3_step_text for t in ("PRODUCT('Stack','Stack'", "PRODUCT('main','main'", "PRODUCT('psu','psu'",
                "NEXT_ASSEMBLY_USAGE_OCCURRENCE('3','MB1'", "NEXT_ASSEMBLY_USAGE_OCCURRENCE('4','MB2'",
                "CARTESIAN_POINT('',(0.,0.,20.))"))
            and _m3_step_text.rstrip().endswith("END-ISO-10303-21;"))
# Assembly BOM: equal parts of both boards on one line, each named with its board
_m3_bom_path = os.path.join(_m3_dir, "Stack", "Project Outputs for Stack", "BOM", "Stack BOM.csv")
_m3_bom_text = open(_m3_bom_path, "rb").read().decode("utf-8", "replace") if os.path.exists(_m3_bom_path) else ""
_m3_bom = (_m3_bom_text.splitlines() == ["Line,Quantity,Designators,Value,Footprint,KiCadAttr,System,Fitted",
               "1,1,MB1:J1,V,Header,through_hole,Connector,Yes",
               '2,3,"MB1:U1, MB2:J1, MB2:J2",V,Header,through_hole,,Yes']
           and os.path.exists(_m3_bom_path[:-3] + "xlsx"))
mb3d_ok = (_m3_file and _m3_shot and _m3_step and _m3_bom and _m3_read_only and um3.get("ok") is True and um3.get("steps_done") == um3.get("steps_total"))
print("Q-215 mb3d", mb3d_ok, um3.get("steps_done"), "/", um3.get("steps_total"), "placements", [[b[0], b[3], b[4], b[5]] for b in _m3_boards], "file", _m3_file, "screenshot", _m3_shot, len(_m3_png), "STEP", _m3_step, "BOM", _m3_bom, "boards unchanged", _m3_read_only, file=sys.stderr)
sheets_ok = sheets_ok and mb3d_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and mb3d_ok")
# QUEUE Q-237: mbstep – with Update on Save the STEP file of an assembly is written by File › Save alone (asserted by the
# script). Here: Stack.step names both boards and has MB2 20 mm up; the choice is kept in the config folder
umst = json.load(open(os.path.join(sys.argv[6], "ui_script_mbstep.json")))
_mst_path = os.path.join(sys.argv[6], "sample_mbstep", "Stack", "Project Outputs for Stack", "STEP", "Stack.step")
_mst_text = open(_mst_path, "rb").read().decode("utf-8", "replace") if os.path.exists(_mst_path) else ""
_mst_file = _mst_text.startswith("ISO-10303-21;") and all("'%s'" % n in _mst_text for n in ("MB1", "MB2")) and "(0.,0.,20.)" in _mst_text
_mst_cfg = os.path.join(sys.argv[6], "mbstep_cfg", "step_live.txt")
_mst_kept = os.path.exists(_mst_cfg) and "Stack.TrMbd" in open(_mst_cfg, "rb").read().decode("utf-8", "replace")
mbstep_ok = (_mst_file and _mst_kept and umst.get("ok") is True and umst.get("steps_done") == umst.get("steps_total"))
print("Q-237 mbstep", mbstep_ok, umst.get("steps_done"), "/", umst.get("steps_total"), "file", _mst_file, len(_mst_text), "kept", _mst_kept, file=sys.stderr)
sheets_ok = sheets_ok and mbstep_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and mbstep_ok")
# QUEUE Q-237: mbsolid – the window of the live link to SolidCraft, on a machine without SolidCraft; the package carries
# the plugin (asserted by the script). Here: the choice to follow every save is kept in the config folder; the Fusion
# add-in is where Fusion looks for it (TRACETIUM_AUTODESK_DIR) and names the installed program (compared as text: the
# package is already removed here)
umso = json.load(open(os.path.join(sys.argv[6], "ui_script_mbsolid.json")))
_mso_kept = os.path.exists(os.path.join(sys.argv[6], "mbsolid_cfg", "solidcraft_live.txt"))
_mso_add = os.path.join(sys.argv[6], "autodesk", "FusionAddins", "tracetium_fusion_live")
_mso_fusion = (all(os.path.exists(os.path.join(_mso_add, n)) for n in ("tracetium_fusion_live.py", "tracetium_fusion_live.manifest", "link_core.py"))
               and os.path.realpath(json.load(open(os.path.join(_mso_add, "settings.json")))["program"]) == os.path.realpath(sys.argv[4]))
mbsolid_ok = (_mso_kept and _mso_fusion and umso.get("ok") is True and umso.get("steps_done") == umso.get("steps_total"))
print("Q-237 mbsolid", mbsolid_ok, umso.get("steps_done"), "/", umso.get("steps_total"), "kept", _mso_kept, "Fusion add-in", _mso_fusion, file=sys.stderr)
sheets_ok = sheets_ok and mbsolid_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and mbsolid_ok")
# QUEUE Q-237: mbcollide – two boards of an assembly at the same place are named as a collision under the 3D view, 20 mm
# up there is none, with Stop at Collisions MB2 stops in front of MB1 (all asserted by the script). Here:
# Stack/Stack.TrMbd read – MB1 at the origin, MB2 at [0, 0, 1.51 mm] (10 pm units), neither turned; the screenshot is a
# PNG file; the four board project files are only read (the fixture texts of mbblock)
umcl = json.load(open(os.path.join(sys.argv[6], "ui_script_mbcollide.json")))
_mcl_dir = os.path.join(sys.argv[6], "sample_mbcollide")
_mcl_path = os.path.join(_mcl_dir, "Stack", "Stack.TrMbd")
_mcl_text = open(_mcl_path, "rb").read().decode("utf-8", "replace") if os.path.exists(_mcl_path) else ""
try:
    _mcl = json.loads(_mcl_text)
except ValueError:
    _mcl = {}
_mcl_boards = sorted([b.get("designator"), (b.get("transform") or {}).get("origin"), (b.get("transform") or {}).get("rotation")] for b in _mcl.get("boards", []))
_mcl_unit = [[1000000000, 0, 0], [0, 1000000000, 0], [0, 0, 1000000000]]
_mcl_file = _mcl_boards == [["MB1", [0, 0, 0], _mcl_unit], ["MB2", [0, 0, 151000000], _mcl_unit]]
_mcl_png_path = os.path.join(_mcl_dir, "mbcollide.png")
_mcl_png = open(_mcl_png_path, "rb").read() if os.path.exists(_mcl_png_path) else b""
_mcl_shot = _mcl_png[:8] == b"\x89PNG\r\n\x1a\n" and len(_mcl_png) > 5000
_mcl_sha = lambda n: _hl_hash.sha256(open(os.path.join(_mcl_dir, n), "rb").read()).hexdigest() if os.path.exists(os.path.join(_mcl_dir, n)) else ""
_mcl_read_only = all(_mcl_sha(n) == v for n, v in _mq_want.items())
mbcollide_ok = (_mcl_file and _mcl_shot and _mcl_read_only and umcl.get("ok") is True and umcl.get("steps_done") == umcl.get("steps_total"))
print("Q-237 mbcollide", mbcollide_ok, umcl.get("steps_done"), "/", umcl.get("steps_total"), "placements", [b[:2] for b in _mcl_boards], "file", _mcl_file, "screenshot", _mcl_shot, len(_mcl_png), "boards unchanged", _mcl_read_only, file=sys.stderr)
sheets_ok = sheets_ok and mbcollide_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and mbcollide_ok")
# Assembly › Put on Connected Board: mbmate – the script opens Stack.TrMbd (a direct connection joins J1 of both
# boards), selects MB2 and puts it on MB1, checks the bounds of the 3D view, takes it back and does it again with the
# button in Properties. Here: the saved placement, worked out by hand – pins 1 to 3 of both J1 at (105, -60),
# (105, -62.54), (105, -65.08) mm, both on the top side, so MB2 is turned half a turn about Y (x -> 210 - x, y kept);
# its top face at 1.6 + 10 mm faces down: Z = 1.6 + 10 + 1.6; the board files are only read
ummt = json.load(open(os.path.join(sys.argv[6], "ui_script_mbmate.json")))
_mmt_dir = os.path.join(sys.argv[6], "sample_mbmate")
try:
    _mmt = json.loads(open(os.path.join(_mmt_dir, "Stack.TrMbd"), "rb").read().decode("utf-8", "replace"))
except (OSError, ValueError):
    _mmt = {}
_mmt_boards = {b.get("designator"): [(b.get("transform") or {}).get("origin"), (b.get("transform") or {}).get("rotation"), b.get("side_up")] for b in _mmt.get("boards", [])}
_mmt_file = _mmt_boards == {"MB1": [[0, 0, 0], [[_m3_one, 0, 0], [0, _m3_one, 0], [0, 0, _m3_one]], "top"],
                            "MB2": [[21000000000, 0, 1320000000], [[-_m3_one, 0, 0], [0, _m3_one, 0], [0, 0, -_m3_one]], "bottom"]}
_mmt_sha = lambda n: _hl_hash.sha256(open(os.path.join(_mmt_dir, n), "rb").read()).hexdigest() if os.path.exists(os.path.join(_mmt_dir, n)) else ""
_mmt_read_only = all(_mmt_sha(n) == v for n, v in _mq_want.items())
mbmate_ok = _mmt_file and _mmt_read_only and ummt.get("ok") is True and ummt.get("steps_done") == ummt.get("steps_total")
print("mbmate", mbmate_ok, ummt.get("steps_done"), "/", ummt.get("steps_total"), "placements", _mmt_boards, "file", _mmt_file, "boards unchanged", _mmt_read_only, file=sys.stderr)
sheets_ok = sheets_ok and mbmate_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and mbmate_ok")
# QUEUE Q-262: autosave_assembly, then autosave_assembly_recover – a new assembly Rec with the board MB1 = main added and
# not saved is auto-saved with no project open, the program is killed, opening Rec.TrMbd offers the copy and Restore
# puts it in place. Here: Rec/Rec.TrMbd holds exactly MB1, the replaced file is kept with no board, no copy is left and
# the board project files are only read
umr = [json.load(open(os.path.join(sys.argv[6], "ui_script_autosave_assembly.json"))), json.load(open(os.path.join(sys.argv[6], "ui_script_autosave_assembly_recover.json")))]
_mr_dir = os.path.join(sys.argv[6], "sample_mbrec")
_mr_rec = os.path.join(_mr_dir, "Rec", ".tracetium-recovery")
def _mr_boards(path):
    try:
        return [[b.get("designator"), b.get("project"), b.get("board")] for b in json.loads(open(path, "rb").read().decode("utf-8", "replace"))["boards"]]
    except (OSError, ValueError, KeyError):
        return None
_mr_sha = lambda n: _hl_hash.sha256(open(os.path.join(_mr_dir, n), "rb").read()).hexdigest() if os.path.exists(os.path.join(_mr_dir, n)) else ""
_mr_files = [_mr_boards(os.path.join(_mr_dir, "Rec", "Rec.TrMbd")) == [["MB1", "../main.kicad_pro", "main.kicad_pcb"]], _mr_boards(os.path.join(_mr_rec, "Rec.TrMbd.before-restore")) == [], not os.path.exists(os.path.join(_mr_rec, "Rec.TrMbd")), all(_mr_sha(n) == v for n, v in _mq_want.items() if n.startswith("main."))]
mbrec_ok = _mr_files == [True] * 4 and all(u.get("ok") is True and u.get("steps_done") == u.get("steps_total") for u in umr)
print("Q-262 autosave_assembly", mbrec_ok, [f'{u.get("steps_done")}/{u.get("steps_total")}' for u in umr], "restored, backup, no copy, boards unchanged", _mr_files, file=sys.stderr)
sheets_ok = sheets_ok and mbrec_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and mbrec_ok")
# Assembly › Connect with Harness: mbharn – the script opens Stack.TrMbd, puts a harness in the place of the direct
# connection between J1 of both boards, adds the same harness file once more and removes that entry. Here: the saved
# assembly has no connection and one harness W1 plugged into both connectors; its file has the connectors P1 and P2 and
# one wire for each pin, from P1 to P2, named after the nets of MB1, all of 0.35 mm² and the first one red as typed in
# the table; the board files are only read
umhn = json.load(open(os.path.join(sys.argv[6], "ui_script_mbharn.json")))
_mhn_dir = os.path.join(sys.argv[6], "sample_mbharn")
def _mhn_read(*path):
    try:
        return json.loads(open(os.path.join(_mhn_dir, *path), "rb").read().decode("utf-8", "replace"))
    except (OSError, ValueError):
        return {}
_mhn = _mhn_read("Stack.TrMbd")
_mhn_h = _mhn_read("Harnesses", "W1.TrHar")
_mhn_p = {c.get("id"): c.get("designator") for c in _mhn_h.get("connectors", [])}
_mhn_b = {b.get("id"): b.get("designator") for b in _mhn.get("boards", [])}
_mhn_c = {c.get("id"): "%s:%s" % (_mhn_b.get(c.get("board")), c.get("designator")) for c in _mhn.get("connectors", [])}
_mhn_uses = [[h.get("designator"), h.get("file"), sorted([_mhn_p.get(e[0]), _mhn_c.get(e[1])] for e in h.get("ends", []))] for h in _mhn.get("harnesses", [])]
_mhn_wires = sorted([_mhn_p.get(w["from"][0]), w["from"][1], _mhn_p.get(w["to"][0]), w["to"][1], w["signal"], w["colour"], w["area"]] for w in _mhn_h.get("wires", []))
_mhn_file = (_mhn.get("connections") == [] and _mhn_uses == [["W1", "Harnesses/W1.TrHar", [["P1", "MB1:J1"], ["P2", "MB2:J1"]]]]
             and _mhn_wires == [["P1", "1", "P2", "1", "VIN", "red", 350000], ["P1", "2", "P2", "2", "GND", "", 350000], ["P1", "3", "P2", "3", "SIG", "", 350000]])
_mhn_sha = lambda n: _hl_hash.sha256(open(os.path.join(_mhn_dir, n), "rb").read()).hexdigest() if os.path.exists(os.path.join(_mhn_dir, n)) else ""
_mhn_read_only = all(_mhn_sha(n) == v for n, v in _mq_want.items())
# the cable led by hand: one route with one point, its Z the typed 40 mm
_mhn_via = [r.get("via") for h in _mhn.get("harnesses", []) for r in h.get("routes", [])]
_mhn_route = len(_mhn_via) == 1 and len(_mhn_via[0]) == 1 and _mhn_via[0][0][2] == 4000000000
# Take Lengths from 3D: every wire is as long as a whole number of mm, longer than the 20 mm for its ends; Wire List: a
# line for each wire with that length, and the parts: 2 housings, 6 contacts, the metres of the red and the other wires
_mhn_long = {w["from"][1]: w["length"] for w in _mhn_h.get("wires", [])}
def _mhn_csv(name):
    import csv
    try:
        with open(os.path.join(_mhn_dir, "Project Outputs for Stack", "Wire List", name), encoding="utf-8", newline="") as f:
            return [r for r in csv.reader(f)][1:]
    except OSError:
        return []
_mhn_list = _mhn_csv("Stack Wire List.csv")
_mhn_parts = _mhn_csv("Stack Harness Parts.csv")
_mhn_mm = {p: str(v // 100000000) for p, v in _mhn_long.items()}
_mhn_tables = (len(_mhn_long) == 3 and all(v > 2000000000 and v % 100000000 == 0 for v in _mhn_long.values())
               and [r[:3] + r[4:6] + r[7:9] + [r[9], r[11]] for r in _mhn_list] == [
                   ["W1", "P1." + p, "MB1:J1", "P2." + p, "MB2:J1", n, c, "0.35", _mhn_mm.get(p)] for p, n, c in [("1", "VIN", "red"), ("2", "GND", ""), ("3", "SIG", "")]]
               and [[r[0], r[3], r[5], r[6]] for r in _mhn_parts] == [["Housing", "3 cavities", "pcs", "W1"], ["Contact", "", "pcs", "W1"], ["Wire", "0.35 mm2", "m", "W1"], ["Wire", "red, 0.35 mm2", "m", "W1"]]
               and [r[4] for r in _mhn_parts[:2]] == ["2", "6"] and all(float(r[4]) > 0 for r in _mhn_parts[2:]))
mbharn_ok = _mhn_file and _mhn_route and _mhn_tables and _mhn_read_only and umhn.get("ok") is True and umhn.get("steps_done") == umhn.get("steps_total")
print("mbharn", mbharn_ok, umhn.get("steps_done"), "/", umhn.get("steps_total"), "harnesses", _mhn_uses, "wires", _mhn_wires, "file", _mhn_file, "route", _mhn_via, "lengths", _mhn_mm, "tables", _mhn_tables, "boards unchanged", _mhn_read_only, file=sys.stderr)
sheets_ok = sheets_ok and mbharn_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and mbharn_ok")
# Assembly › Add Mechanical Part…: mbpart – the script adds the box of Mechanics/Case.step twice, removes the second
# part and gives the first one a name, a colour, 40 % opacity and the place Z 60 mm. Here: the saved assembly holds that
# one part and still both boards; the board files and the STEP file are only read
umpt = json.load(open(os.path.join(sys.argv[6], "ui_script_mbpart.json")))
_mpt_dir = os.path.join(sys.argv[6], "sample_mbpart")
try:
    _mpt = json.loads(open(os.path.join(_mpt_dir, "Stack.TrMbd"), "rb").read().decode("utf-8", "replace"))
except (OSError, ValueError):
    _mpt = {}
_mpt_parts = [[p.get("designator"), p.get("file"), p.get("transform", {}).get("origin"), p.get("colour"), p.get("opacity")] for p in _mpt.get("parts", [])]
_mpt_file = len(_mpt.get("boards", [])) == 2 and _mpt_parts == [["Housing", "Mechanics/Case.step", [0, 0, 6000000000], "#c04020", 40]]
_mpt_sha = lambda n: _hl_hash.sha256(open(os.path.join(_mpt_dir, n), "rb").read()).hexdigest() if os.path.exists(os.path.join(_mpt_dir, n)) else ""
_mpt_read_only = all(_mpt_sha(n) == v for n, v in _mq_want.items()) and _mpt_sha(os.path.join("Mechanics", "Case.step")) == "81a15af86292180577735012a2c7c9aa6b263959f28c905074c16a77546b4b6b"
# the part is in both exports: the STEP file has it in the colour of the assembly, the bill of materials as a line
_mpt_out = os.path.join(_mpt_dir, "Project Outputs for Stack")
_mpt_text = lambda *n: open(os.path.join(_mpt_out, *n), "rb").read().decode("utf-8", "replace") if os.path.exists(os.path.join(_mpt_out, *n)) else ""
_mpt_step_text = _mpt_text("STEP", "Stack.step")
_mpt_step = (all(t in _mpt_step_text for t in ("'MB1'", "'MB2'", "'Housing'", "COLOUR_RGB('',0.7529411764705882,0.25098039215686274,0.12549019607843137)"))
             and _mpt_step_text.rstrip().endswith("END-ISO-10303-21;"))
_mpt_bom = "1,1,Housing,Case,,,,Yes" in _mpt_text("BOM", "Stack BOM.csv").splitlines()
mbpart_ok = _mpt_file and _mpt_read_only and _mpt_step and _mpt_bom and umpt.get("ok") is True and umpt.get("steps_done") == umpt.get("steps_total")
print("mbpart", mbpart_ok, umpt.get("steps_done"), "/", umpt.get("steps_total"), "parts", _mpt_parts, "file", _mpt_file, "STEP", _mpt_step, "BOM", _mpt_bom, "boards and STEP file unchanged", _mpt_read_only, file=sys.stderr)
sheets_ok = sheets_ok and mbpart_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and mbpart_ok")
# A cable to a mechanical part: mbplug – the script places the box in the middle of the 3D view, puts a connector on it
# with a click there, names it Lead with the pins 1, 2, 3, gives the wire of pin 3 a place of its own and joins it to
# MB1:J1 with Connect with Harness. Here: the saved part has that connector on its top face, the cable leaving upwards,
# and the place of pin 3 (Y 0.3 mm) there too; W1 is plugged into both and has a wire for
# each pin; the board files and the STEP file are only read
umpg = json.load(open(os.path.join(sys.argv[6], "ui_script_mbplug.json")))
_mpg_dir = os.path.join(sys.argv[6], "sample_mbplug")
def _mpg_read(*path):
    try:
        return json.loads(open(os.path.join(_mpg_dir, *path), "rb").read().decode("utf-8", "replace"))
    except (OSError, ValueError):
        return {}
_mpg = _mpg_read("Stack.TrMbd")
_mpg_h = _mpg_read("Harnesses", "W1.TrHar")
_mpg_p = {c.get("id"): c.get("designator") for c in _mpg_h.get("connectors", [])}
_mpg_b = {b.get("id"): b.get("designator") for b in _mpg.get("boards", [])}
_mpg_c = {c.get("id"): "%s:%s" % (_mpg_b.get(c.get("board")), c.get("designator")) for c in _mpg.get("connectors", [])}
_mpg_plugs = [(p.get("designator"), c) for p in _mpg.get("parts", []) for c in p.get("connectors", [])]
_mpg_c.update({c.get("id"): "%s:%s" % (n, c.get("designator")) for n, c in _mpg_plugs})
_mpg_uses = [[h.get("designator"), h.get("file"), sorted([_mpg_p.get(e[0]), _mpg_c.get(e[1])] for e in h.get("ends", []))] for h in _mpg.get("harnesses", [])]
_mpg_wires = sorted([_mpg_p.get(w["from"][0]), w["from"][1], _mpg_p.get(w["to"][0]), w["to"][1], w["signal"]] for w in _mpg_h.get("wires", []))
_mpg_at = [[c.get("designator"), c.get("pins"), c.get("out"), c.get("at")] for _, c in _mpg_plugs]
_mpg_file = (_mpg_uses == [["W1", "Harnesses/W1.TrHar", [["P1", "MB1:J1"], ["P2", "Case:Lead"]]]]
             and _mpg_wires == [["P1", "1", "P2", "1", "VIN"], ["P1", "2", "P2", "2", "GND"], ["P1", "3", "P2", "3", "SIG"]])
_mpg_top = (len(_mpg_at) == 1 and _mpg_at[0][:3] == ["Lead", ["1", "2", "3"], [0, 0, 1000000000]]
            and abs(_mpg_at[0][3][0]) <= 80000000 and abs(_mpg_at[0][3][1]) <= 40000000 and _mpg_at[0][3][2] == 45000000)
_mpg_pin = [c.get("places") for _, c in _mpg_plugs]
_mpg_pin_ok = (len(_mpg_pin) == 1 and isinstance(_mpg_pin[0], list) and len(_mpg_pin[0]) == 1 and _mpg_pin[0][0][0] == "3"
               and abs(_mpg_pin[0][0][1][0]) <= 80000000 and _mpg_pin[0][0][1][1:] == [30000000, 45000000])
_mpg_sha = lambda n: _hl_hash.sha256(open(os.path.join(_mpg_dir, n), "rb").read()).hexdigest() if os.path.exists(os.path.join(_mpg_dir, n)) else ""
_mpg_read_only = all(_mpg_sha(n) == v for n, v in _mq_want.items()) and _mpg_sha(os.path.join("Mechanics", "Case.step")) == "81a15af86292180577735012a2c7c9aa6b263959f28c905074c16a77546b4b6b"
mbplug_ok = _mpg_file and _mpg_top and _mpg_pin_ok and _mpg_read_only and umpg.get("ok") is True and umpg.get("steps_done") == umpg.get("steps_total")
print("mbplug", mbplug_ok, umpg.get("steps_done"), "/", umpg.get("steps_total"), "harnesses", _mpg_uses, "wires", _mpg_wires, "file", _mpg_file, "connector", _mpg_at, "on top", _mpg_top, "place of pin 3", _mpg_pin, _mpg_pin_ok, "boards and STEP file unchanged", _mpg_read_only, file=sys.stderr)
sheets_ok = sheets_ok and mbplug_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and mbplug_ok")
# QUEUE Q-237: mbcollide – two boards of an assembly at the same place are named as a collision under the 3D view, 20 mm
# up there is none, with Stop at Collisions MB2 stops in front of MB1 (all asserted by the script). Here:
# Stack/Stack.TrMbd read – MB1 at the origin, MB2 at [0, 0, 1.51 mm] (10 pm units), neither turned; the screenshot is a
# PNG file; the four board project files are only read (the fixture texts of mbblock)
umcl = json.load(open(os.path.join(sys.argv[6], "ui_script_mbcollide.json")))
_mcl_dir = os.path.join(sys.argv[6], "sample_mbcollide")
_mcl_path = os.path.join(_mcl_dir, "Stack", "Stack.TrMbd")
_mcl_text = open(_mcl_path, "rb").read().decode("utf-8", "replace") if os.path.exists(_mcl_path) else ""
try:
    _mcl = json.loads(_mcl_text)
except ValueError:
    _mcl = {}
_mcl_boards = sorted([b.get("designator"), (b.get("transform") or {}).get("origin"), (b.get("transform") or {}).get("rotation")] for b in _mcl.get("boards", []))
_mcl_unit = [[1000000000, 0, 0], [0, 1000000000, 0], [0, 0, 1000000000]]
_mcl_file = _mcl_boards == [["MB1", [0, 0, 0], _mcl_unit], ["MB2", [0, 0, 151000000], _mcl_unit]]
_mcl_png_path = os.path.join(_mcl_dir, "mbcollide.png")
_mcl_png = open(_mcl_png_path, "rb").read() if os.path.exists(_mcl_png_path) else b""
_mcl_shot = _mcl_png[:8] == b"\x89PNG\r\n\x1a\n" and len(_mcl_png) > 5000
_mcl_sha = lambda n: _hl_hash.sha256(open(os.path.join(_mcl_dir, n), "rb").read()).hexdigest() if os.path.exists(os.path.join(_mcl_dir, n)) else ""
_mcl_read_only = all(_mcl_sha(n) == v for n, v in _mq_want.items())
mbcollide_ok = (_mcl_file and _mcl_shot and _mcl_read_only and umcl.get("ok") is True and umcl.get("steps_done") == umcl.get("steps_total"))
print("Q-237 mbcollide", mbcollide_ok, umcl.get("steps_done"), "/", umcl.get("steps_total"), "placements", [b[:2] for b in _mcl_boards], "file", _mcl_file, "screenshot", _mcl_shot, len(_mcl_png), "boards unchanged", _mcl_read_only, file=sys.stderr)
sheets_ok = sheets_ok and mbcollide_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and mbcollide_ok")
# QUEUE Q-237: mbcable – a cable without room between two boards is named as a collision, with room there is none (both
# asserted by the script). Here: Stack.TrMbd has the harness W1 and MB2 at [5, 0, 40 mm]; the screenshot is a PNG file
umcb = json.load(open(os.path.join(sys.argv[6], "ui_script_mbcable.json")))
_mcb_dir = os.path.join(sys.argv[6], "sample_mbcable")
try:
    _mcb = json.loads(open(os.path.join(_mcb_dir, "Stack.TrMbd"), "rb").read().decode("utf-8", "replace"))
except (OSError, ValueError):
    _mcb = {}
_mcb_at = [(b.get("transform") or {}).get("origin") for b in _mcb.get("boards", []) if b.get("designator") == "MB2"]
_mcb_file = _mcb_at == [[500000000, 0, 4000000000]] and [h.get("designator") for h in _mcb.get("harnesses", [])] == ["W1"]
_mcb_png_path = os.path.join(_mcb_dir, "mbcable.png")
_mcb_png = open(_mcb_png_path, "rb").read() if os.path.exists(_mcb_png_path) else b""
_mcb_shot = _mcb_png[:8] == b"\x89PNG\r\n\x1a\n" and len(_mcb_png) > 5000
mbcable_ok = _mcb_file and _mcb_shot and umcb.get("ok") is True and umcb.get("steps_done") == umcb.get("steps_total")
print("Q-237 mbcable", mbcable_ok, umcb.get("steps_done"), "/", umcb.get("steps_total"), "MB2", _mcb_at, "file", _mcb_file, "screenshot", _mcb_shot, len(_mcb_png), file=sys.stderr)
sheets_ok = sheets_ok and mbcable_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and mbcable_ok")
# QUEUE R-Q-115 (review S1-1): rq115 – the via placed with 0.65 / 0.35 mm typed is saved with exactly those sizes:
# x / y (1000, 401.5748) mil (the click on the 0.1 mm snap grid), diameter 255906, hole 137795 (1e-4 mil)
urq115 = json.load(open(os.path.join(sys.argv[6], "ui_script_rq115.json")))
_rq115 = open(os.path.join(sys.argv[6], "sample_rq115", "Demo.PcbDoc"), "rb").read()
rq115_saved = _rq115.count(_st.pack("<4i", 10000000, 4015748, 255906, 137795))
rq115_ok = rq115_saved == 1 and urq115.get("ok") is True and urq115.get("steps_done") == urq115.get("steps_total")
print("R-Q-115 rq115", rq115_ok, urq115.get("steps_done"), "/", urq115.get("steps_total"), "via", rq115_saved, file=sys.stderr)
sheets_ok = sheets_ok and rq115_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and rq115_ok")
# QUEUE R-Q-126 (review S1-1): rq126 – the saved board record has 7 corners (VX0–VX7, no VX8) with the chamfer
# (0,5)–(5,0) mm and the 5 mm square off the lower-right corner ((35,5) and (40,5) mm); the region turned into a
# Polygon Cutout is on BOTTOM (KIND=1), none is left on TOPOVERLAY; the exploded pour: at least 10 Tracks6 and at most 60
# Regions6 records
urq126 = json.load(open(os.path.join(sys.argv[6], "ui_script_rq126.json")))
_rq126d = os.path.join(sys.argv[6], "sample_rq126", "Demo.PcbDoc")
_rq126b = _cfb_stream(_rq126d, "Board6/Data").decode("latin1")
_rq126g = _cfb_stream(_rq126d, "Regions6/Data") or b""
def _rq126_v(x, y):
    return _re.search(r"\|VX(\d+)=" + _re.escape(x) + r"\|VY\1=" + _re.escape(y) + r"\|", _rq126b) is not None
def _rq126_count(st):
    a = _cfb_stream(_rq126d, st) or b""
    n, i = 0, 0
    while i + 5 <= len(a):
        n += 1
        i += 5 + _st.unpack("<I", a[i + 1:i + 5])[0]
    return n
rq126_saved = ["|VX7=" in _rq126b, "|VX8=" not in _rq126b, _rq126_v("0mil", "196.8504mil"), _rq126_v("196.8504mil", "0mil"), _rq126_v("1377.9528mil", "196.8504mil"), _rq126_v("1574.8031mil", "196.8504mil"), b"V7_LAYER=BOTTOM|NAME= |KIND=1|" in _rq126g, b"V7_LAYER=TOPOVERLAY" not in _rq126g]
_rq126_t, _rq126_r = _rq126_count("Tracks6/Data"), _rq126_count("Regions6/Data")
rq126_ok = rq126_saved == [True] * 8 and _rq126_t >= 10 and _rq126_r <= 60 and urq126.get("ok") is True and urq126.get("steps_done") == urq126.get("steps_total")
print("R-Q-126 rq126", rq126_ok, urq126.get("steps_done"), "/", urq126.get("steps_total"), rq126_saved, "tracks", _rq126_t, "regions", _rq126_r, file=sys.stderr)
sheets_ok = sheets_ok and rq126_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and rq126_ok")
# QUEUE R-Q-136 (review S1-1): rq136 – with Selection Filter "Other" off the press-drag did not move the guide: the
# saved board record has guide 0 vertical at x = 20 mm (787.4016mil) and no second guide
urq136 = json.load(open(os.path.join(sys.argv[6], "ui_script_rq136.json")))
_rq136b = _cfb_stream(os.path.join(sys.argv[6], "sample_rq136", "Demo.PcbDoc"), "Board6/Data").decode("latin1")
rq136_saved = ["|GU0_X1=787.4016mil|GU0_Y1=-99999mil|GU0_X2=787.4016mil|GU0_Y2=99999mil|" in _rq136b, "|GU1_" not in _rq136b]
rq136_ok = rq136_saved == [True] * 2 and urq136.get("ok") is True and urq136.get("steps_done") == urq136.get("steps_total")
print("R-Q-136 rq136", rq136_ok, urq136.get("steps_done"), "/", urq136.get("steps_total"), rq136_saved, file=sys.stderr)
sheets_ok = sheets_ok and rq136_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and rq136_ok")
# QUEUE Q-134: q134 – the saved Child.SchDoc has the net label at R1 pin 1 (300,400) saying GND and the one at pin 2
# (500,200) saying SIG (swapped back by the net-label method), no power port / port left; the project file has
# PinSwapBy_Pin=0
uq134 = json.load(open(os.path.join(sys.argv[6], "ui_script_q134.json")))
_q134s = _cfb_stream(os.path.join(sys.argv[6], "sample_q134", "Child.SchDoc"), "FileHeader").decode("latin1")
_q134p = open(os.path.join(sys.argv[6], "sample_q134", "Demo.PrjPcb"), encoding="latin1").read()
q134_saved = [bool(_re.search(r"\|RECORD=25\|[^\x00]*Location\.X=300\|Location\.Y=400\|[^\x00]*Text=GND\|", _q134s)), bool(_re.search(r"\|RECORD=25\|[^\x00]*Location\.X=500\|Location\.Y=200\|[^\x00]*Text=SIG\|", _q134s)), "|RECORD=17|" not in _q134s, "|RECORD=18|" not in _q134s, "PinSwapBy_Pin=0" in _q134p]
q134_ok = q134_saved == [True] * 5 and uq134.get("ok") is True and uq134.get("steps_done") == uq134.get("steps_total")
print("Q-134 q134", q134_ok, uq134.get("steps_done"), "/", uq134.get("steps_total"), q134_saved, file=sys.stderr)
sheets_ok = sheets_ok and q134_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and q134_ok")
# R2 drag fix: the saved Child.SchDoc has the branch wire (250,230)-(300,230) (10 mil units) and the stretched pin-2
# wire still passes (300,230) and starts at the moved pin end (300,210); the old stretch left (300,210)-(300,200)
und = json.load(open(os.path.join(sys.argv[6], "ui_script_nodialog.json")))
nodialog_helper = os.path.exists(os.path.join(sys.argv[6], "zenity_called.txt"))
nodialog_ok = und.get("ok") is True and und.get("steps_done") == und.get("steps_total") and not nodialog_helper
utd = json.load(open(os.path.join(sys.argv[6], "ui_script_tdrag.json")))
_tdw = open(os.path.join(sys.argv[6], "sample_tdrag", "Child.SchDoc"), "rb").read()
def _pts(rec):
    kv = dict(x.split("=", 1) for x in rec.split("|") if "=" in x)
    return [(int(kv.get(f"X{i}", 0)), int(kv.get(f"Y{i}", 0))) for i in range(1, int(kv.get("LocationCount", 0)) + 1)]
_tdl = [_pts(m.group().decode()) for m in _re.finditer(rb"\|RECORD=27\|[^\x00]*", _tdw)]
def _on(pl, q):
    return any(min(a[0], b[0]) <= q[0] <= max(a[0], b[0]) and min(a[1], b[1]) <= q[1] <= max(a[1], b[1])
               and (b[0] - a[0]) * (q[1] - a[1]) == (b[1] - a[1]) * (q[0] - a[0]) for a, b in zip(pl, pl[1:]))
_branch = any(sorted([w[0], w[-1]]) == [(250, 230), (300, 230)] for w in _tdl)
_pinw = [w for w in _tdl if (300, 210) in (w[0], w[-1]) and (500, 200) in (w[0], w[-1])]
tdrag_saved = {"wires": _tdl, "branch": _branch, "pin_wire_keeps_T": bool(_pinw) and _on(_pinw[0], (300, 230))}
tdrag_ok = _branch and tdrag_saved["pin_wire_keeps_T"]
sheets_ok = sheets_ok and utd.get("ok") is True and utd.get("steps_done") == utd.get("steps_total") and tdrag_ok and nodialog_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and utd.get(\"ok\") is True and utd.get(\"steps_done\") == utd.get(\"steps_total\") and tdrag_")
uth = json.load(open(os.path.join(sys.argv[6], "ui_script_theme.json")))
brand_icons = int(open(os.path.join(sys.argv[6], "brand_icons.txt")).read().strip() or 0)
sheets_ok = sheets_ok and uth.get("ok") is True and uth.get("steps_done") == uth.get("steps_total") and brand_icons >= 1
note_sheets("install_test.sh sheets_ok = sheets_ok and uth.get(\"ok\") is True and uth.get(\"steps_done\") == uth.get(\"steps_total\") and brand_")
utb = json.load(open(os.path.join(sys.argv[6], "ui_script_titleblock.json")))
sheets_ok = sheets_ok and utb.get("ok") is True and utb.get("steps_done") == utb.get("steps_total")
note_sheets("install_test.sh sheets_ok = sheets_ok and utb.get(\"ok\") is True and utb.get(\"steps_done\") == utb.get(\"steps_total\")")
# QUEUE Q-240: Standard title block (A4 drawn as measured, unknown sheet style placeholder + Messages line) and parameter precedence
# (document value * -> project parameter); every byte patch of the sample hit exactly once
utbp = json.load(open(os.path.join(sys.argv[6], "ui_script_tbprec.json")))
_tbp_f = os.path.join(sys.argv[6], "patch_tbprec.txt")
tbp_hits = open(_tbp_f).read().strip() if os.path.isfile(_tbp_f) else ""
tbprec_ok = utbp.get("ok") is True and utbp.get("steps_done") == utbp.get("steps_total") and tbp_hits == "1 1 1 1"
print("Q-240 tbprec", tbprec_ok, utbp.get("steps_done"), "/", utbp.get("steps_total"), "patch hits", tbp_hits, file=sys.stderr)
sheets_ok = sheets_ok and tbprec_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and tbprec_ok")
# QUEUE Q-030: measured reference zones of the standard sheet styles – A2 (Top.SchDoc patched) exactly 24 labels,
# A1 (Child.SchDoc patched) exactly 32; both byte patches hit exactly once
uzn = json.load(open(os.path.join(sys.argv[6], "ui_script_zones.json")))
_zn_f = os.path.join(sys.argv[6], "patch_zones.txt")
zn_hits = open(_zn_f).read().strip() if os.path.isfile(_zn_f) else ""
_zn_d = {x["path"][:2]: x.get("detail", "") for x in uzn.get("steps", []) if x["path"].startswith(("A2 zones", "A1 zones"))}
zones_ok = uzn.get("ok") is True and uzn.get("steps_done") == uzn.get("steps_total") and zn_hits == "1 1" and _zn_d.get("A2", "").startswith("zone_labels 24 ") and _zn_d.get("A1", "").startswith("zone_labels 32 ")
print("Q-030 zones", zones_ok, uzn.get("steps_done"), "/", uzn.get("steps_total"), "patch hits", zn_hits, "A2", _zn_d.get("A2"), "A1", _zn_d.get("A1"), file=sys.stderr)
sheets_ok = sheets_ok and zones_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and zones_ok")
# QUEUE Q-428: ReferenceZonesOn=T (Top.SchDoc patched, one hit) draws no zone label; a new sheet draws its 16
uzo = json.load(open(os.path.join(sys.argv[6], "ui_script_zonesoff.json")))
_zo_f = os.path.join(sys.argv[6], "patch_zonesoff.txt")
zo_hits = open(_zo_f).read().strip() if os.path.isfile(_zo_f) else ""
_zo_d = {x["path"][:3]: x.get("detail", "") for x in uzo.get("steps", []) if x["path"].startswith(("zones off", "new sheet"))}
zonesoff_ok = uzo.get("ok") is True and uzo.get("steps_done") == uzo.get("steps_total") and zo_hits == "1" and _zo_d.get("zon", "").startswith("zone_labels 0 ") and _zo_d.get("new", "").startswith("zone_labels 16 ")
print("Q-428 zonesoff", zonesoff_ok, uzo.get("steps_done"), "/", uzo.get("steps_total"), "patch hits", zo_hits, "off", _zo_d.get("zon"), "new", _zo_d.get("new"), file=sys.stderr)
sheets_ok = sheets_ok and zonesoff_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and zonesoff_ok")
umen = json.load(open(os.path.join(sys.argv[6], "ui_script_mention.json")))
sheets_ok = sheets_ok and umen.get("ok") is True and umen.get("steps_done") == umen.get("steps_total")
note_sheets("install_test.sh sheets_ok = sheets_ok and umen.get(\"ok\") is True and umen.get(\"steps_done\") == umen.get(\"steps_total\")")
ust = json.load(open(os.path.join(sys.argv[6], "ui_script_status.json")))
sheets_ok = sheets_ok and ust.get("ok") is True and ust.get("steps_done") == ust.get("steps_total")
note_sheets("install_test.sh sheets_ok = sheets_ok and ust.get(\"ok\") is True and ust.get(\"steps_done\") == ust.get(\"steps_total\")")
upl = json.load(open(os.path.join(sys.argv[6], "ui_script_palette.json")))
sheets_ok = sheets_ok and upl.get("ok") is True and upl.get("steps_done") == upl.get("steps_total")
note_sheets("install_test.sh sheets_ok = sheets_ok and upl.get(\"ok\") is True and upl.get(\"steps_done\") == upl.get(\"steps_total\")")
umsg = json.load(open(os.path.join(sys.argv[6], "ui_script_messages.json")))
sheets_ok = sheets_ok and umsg.get("ok") is True and umsg.get("steps_done") == umsg.get("steps_total")
note_sheets("install_test.sh sheets_ok = sheets_ok and umsg.get(\"ok\") is True and umsg.get(\"steps_done\") == umsg.get(\"steps_total\")")
uof = json.load(open(os.path.join(sys.argv[6], "ui_script_openfolder.json")))
_of_seen = os.path.join(sys.argv[6], "ui_script_openfolder.folders.txt")
of_folders = [l.strip() for l in open(_of_seen)] if os.path.exists(_of_seen) else []
of_helper = os.path.exists(os.path.join(sys.argv[6], "openfolder_helper_called.txt"))
_of_want = os.path.realpath(os.path.join(sys.argv[6], "sample_openfolder", "Project Outputs for Demo"))
of_ok = uof.get("skipped") is not None or (uof.get("ok") is True and uof.get("steps_done") == uof.get("steps_total")
        and len(of_folders) == 1 and of_folders[0].startswith(_of_want) and not of_helper)
sheets_ok = sheets_ok and of_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and of_ok")
uv3 = json.load(open(os.path.join(sys.argv[6], "ui_script_view3d.json")))
# QUEUE Q-396: view3dpresets – every preset of View › 3D View Control by menu, right-click menu and key (asserted by the
# script from the label of the 3D view); here: the screenshot of the isometric view is a PNG file
uvp396 = json.load(open(os.path.join(sys.argv[6], "ui_script_view3dpresets.json")))
_vp396_path = os.path.join(sys.argv[6], "sample_view3dpresets", "view3dpresets.png")
_vp396_png = open(_vp396_path, "rb").read() if os.path.exists(_vp396_path) else b""
_vp396_shot = _vp396_png[:8] == b"\x89PNG\r\n\x1a\n" and len(_vp396_png) > 5000
view3dpresets_ok = _vp396_shot and uvp396.get("ok") is True and uvp396.get("steps_done") == uvp396.get("steps_total")
sheets_ok = sheets_ok and view3dpresets_ok
note_sheets("install_test.sh Q-396 view3dpresets_ok")
print("Q-396 view3dpresets", view3dpresets_ok, uvp396.get("steps_done"), "/", uvp396.get("steps_total"), "screenshot", _vp396_shot, len(_vp396_png), file=sys.stderr)
# symboldraw - the arc and the polygon drawn in the library editor are in the saved library, as parts of the symbol
usdraw = json.load(open(os.path.join(sys.argv[6], "ui_script_symboldraw.json")))
_sd_lib = open(os.path.join(sys.argv[6], "sample_symboldraw", "Sample.SchLib"), "rb").read()
symdraw_saved = [_sd_lib.count(b"|RECORD=" + r + b"|IsNotAccesible=T|OwnerPartId=1|") for r in (b"12", b"7")]
symdraw_ok = symdraw_saved == [1, 1] and usdraw.get("ok") is True and usdraw.get("steps_done") == usdraw.get("steps_total")
sheets_ok = sheets_ok and symdraw_ok
note_sheets("install_test.sh symdraw_ok")
print("symboldraw", symdraw_saved, usdraw.get("steps_done"), "/", usdraw.get("steps_total"), file=sys.stderr)
# Q-509: symbolwizard - the part made from pins.csv is in the library (2 parts, the negated name) and on the saved sheet
usw509 = json.load(open(os.path.join(sys.argv[6], "ui_script_symbolwizard.json")))
_sw_lib = open(os.path.join(sys.argv[6], "sample_symbolwizard", "Sample.SchLib"), "rb").read()
_sw_doc = open(os.path.join(sys.argv[6], "sample_symbolwizard", "Child.SchDoc"), "rb").read()
symwiz_saved = [_sw_lib.count(b"|LIBREFERENCE=WIZ6|") == 1, b"\x0aR\\E\\S\\E\\T\\\x012" in _sw_lib,
                b"|LibReference=WIZ6|" in _sw_doc, b"|Name=R\\E\\S\\E\\T\\|" in _sw_doc]
symwiz_ok = symwiz_saved == [True] * 4 and usw509.get("ok") is True and usw509.get("steps_done") == usw509.get("steps_total")
sheets_ok = sheets_ok and symwiz_ok
note_sheets("install_test.sh Q-509 symwiz_ok")
print("Q-509 symbolwizard", symwiz_saved, usw509.get("steps_done"), "/", usw509.get("steps_total"), file=sys.stderr)
ufw = json.load(open(os.path.join(sys.argv[6], "ui_script_fpwizard.json")))
_fl = open(os.path.join(sys.argv[6], "sample_fpwizard", "Sample.PcbLib"), "rb").read()
fpw_saved = [_fl.count(b"|PATTERN=RESC1608X55L|"), _fl.count(b"|PATTERN=SOIC127P600X175-14N|")]
# 3D bodies: chip 0603 L = 2 end caps + body (0.55 mm), SOIC = 1 body on A1 0.1 mm (1.75 mm)
fpw_saved += [_fl.count(b"STANDOFFHEIGHT=0mil|OVERALLHEIGHT=21.6535mil|"), _fl.count(b"STANDOFFHEIGHT=3.937mil|OVERALLHEIGHT=68.8976mil|")]
fpw_saved += [_fl.count(b"|PATTERN=E2B_R0603|"), _fl.count(b"|PATTERN=E2B_C0402|"), _fl.count(b"|PATTERN=BAD|")]
fpw_saved += [_fl.count(b"|PATTERN=E2B_SOT23-5|"), _fl.count(b"|PATTERN=E2B_LQFP64|")]
fpw_saved += [_fl.count(b"|PATTERN=E2B_QFN20|")]
# R20261107T0909 paste array: 4 top-paste fill records (kind 6, layer 35, V7 code 0x01030008 @42) in the library
import re as _re
fpw_saved += [len(_re.findall(rb"\x06\x32\x00\x00\x00\x23\x0c\x00\xff{10}.{29}\x08\x00\x03\x01", _fl, _re.S))]
fpw_ok = fpw_saved == [1, 1, 3, 1, 1, 1, 0, 1, 1, 1, 4]
sheets_ok = sheets_ok and ufw.get("ok") is True and ufw.get("steps_done") == ufw.get("steps_total") and fpw_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and ufw.get(\"ok\") is True and ufw.get(\"steps_done\") == ufw.get(\"steps_total\") and fpw_ok")
sheets_ok = sheets_ok and uv3.get("ok") is True and uv3.get("steps_done") == uv3.get("steps_total")
note_sheets("install_test.sh sheets_ok = sheets_ok and uv3.get(\"ok\") is True and uv3.get(\"steps_done\") == uv3.get(\"steps_total\")")
utst = json.load(open(os.path.join(sys.argv[6], "ui_script_toast.json")))
sheets_ok = sheets_ok and utst.get("ok") is True and utst.get("steps_done") == utst.get("steps_total")
note_sheets("install_test.sh sheets_ok = sheets_ok and utst.get(\"ok\") is True and utst.get(\"steps_done\") == utst.get(\"steps_total\")")
ulset = json.load(open(os.path.join(sys.argv[6], "ui_script_layersets.json")))
sheets_ok = sheets_ok and ulset.get("ok") is True and ulset.get("steps_done") == ulset.get("steps_total")
note_sheets("install_test.sh sheets_ok = sheets_ok and ulset.get(\"ok\") is True and ulset.get(\"steps_done\") == ulset.get(\"steps_total\")")
urp = json.load(open(os.path.join(sys.argv[6], "ui_script_routepanel.json")))
sheets_ok = sheets_ok and urp.get("ok") is True and urp.get("steps_done") == urp.get("steps_total")
note_sheets("install_test.sh sheets_ok = sheets_ok and urp.get(\"ok\") is True and urp.get(\"steps_done\") == urp.get(\"steps_total\")")
# Q-042 step 8 (spec §7 / §8): the router in the installed app. (a) route_budget.json: every session kind made its 600
# preview updates on the dense board with p95 < 16 ms; (b) the six router ui-scripts – drag with push (dragshove),
# look-ahead, pair arc corners, pair / skew tuning, Matched Lengths – ran to the end, each prints the preview times the
# app measured, and the boards they saved hold the copper: the count Save reports and the records that start at the
# points the script clicked (router-computed coordinates are not compared – the scripts read those in Properties)
try:
    rb = json.load(open(os.path.join(sys.argv[6], "route_budget.json")))
except Exception as e:
    rb = {"ok": False, "error": str(e), "rows": []}
for _r in rb.get("rows", []):
    print("Q-042 budget %-14s %4d updates  p50 %7.3f ms  p95 %7.3f ms  max %7.3f ms  %s" % (_r["kind"], _r["updates"], _r["p50_ms"], _r["p95_ms"], _r["max_ms"], "ok" if _r["ok"] else "OVER"), file=sys.stderr)
route_budget_ok = rb.get("ok") is True and len(rb.get("rows", [])) == 7 and all(_r["updates"] == 600 and _r["p95_ms"] < 16.0 for _r in rb["rows"])
print("Q-042 route budget", route_budget_ok, (rb.get("board") or {}), file=sys.stderr)
_q42 = {"dragshove": json.load(open(os.path.join(sys.argv[6], "ui_script_dragshove.json"))),
        "lookahead": json.load(open(os.path.join(sys.argv[6], "ui_script_lookahead.json"))),
        "pairarc": json.load(open(os.path.join(sys.argv[6], "ui_script_pairarc.json"))),
        "tunepair": json.load(open(os.path.join(sys.argv[6], "ui_script_tunepair.json"))),
        "tuneskew": json.load(open(os.path.join(sys.argv[6], "ui_script_tuneskew.json"))),
        "matched": json.load(open(os.path.join(sys.argv[6], "ui_script_matched.json"))),
        "tuneclip": json.load(open(os.path.join(sys.argv[6], "ui_script_tuneclip.json"))),
        "tunepairarc": json.load(open(os.path.join(sys.argv[6], "ui_script_tunepairarc.json"))),
        # Q-051 (router quality) scripts ride the same check: ran to the end, preview times, saved records
        "routemodes": json.load(open(os.path.join(sys.argv[6], "ui_script_routemodes.json"))),
        # Q-095: the router leftovers (accelerators, rule picks, boundaries, blocking rule, lock mark, break)
        "routekeys": json.load(open(os.path.join(sys.argv[6], "ui_script_routekeys.json"))),
        "gloss": json.load(open(os.path.join(sys.argv[6], "ui_script_gloss.json"))),
        "loopremoval": json.load(open(os.path.join(sys.argv[6], "ui_script_loopremoval.json"))),
        "follow": json.load(open(os.path.join(sys.argv[6], "ui_script_follow.json"))),
        "autotune": json.load(open(os.path.join(sys.argv[6], "ui_script_autotune.json")))}
_q42_i = lambda *v: _re.escape(_st.pack("<%di" % len(v), *v))
_q42_w = _q42_i(100000)
_q42_any = lambda n: b".{%d}" % (4 * n)
# records (x1, y1, x2, y2, width in 1e-4 mil): the SIG track the script placed and never moved; the first piece of the
# dragged GND track (its start stays); the first head piece from the GND pad; the P member's piece from pad P1
_q42_want = {"dragshove": (lambda a: a == 4, [_q42_i(10511811, 11299213, 15000000, 11299213, 100000), _q42_i(10511811, 10984252) + _q42_any(2) + _q42_w]),
             "lookahead": (lambda a: a == 2, [_q42_i(5700000, 6000000, 5700000) + _q42_any(1) + _q42_w]),
             "pairarc": (lambda a: a == 8, [_q42_i(2519685, 3228346, 2519685) + _q42_any(1) + _q42_w]),
             "tunepair": (lambda a: a >= 14, [_q42_i(2519685, 3228346, 2519685) + _q42_any(1) + _q42_w]),
             "tuneskew": (lambda a: a >= 10, [_q42_i(2519685, 3228346, 2519685) + _q42_any(1) + _q42_w]),
             # tuneclip: five full bumps of eight pieces and the ends, the first piece from the SIG pad to the pattern
             "tuneclip": (lambda a: a == 41, [_q42_i(6300000, 6000000) + _q42_any(1) + _q42_i(6000000, 100000)]),
             # tunepairarc: the straight pieces and the arcs of both members, the first piece from pad P1
             "tunepairarc": (lambda a: a == 19, [_q42_i(2519685, 3228346, 2519685) + _q42_any(1) + _q42_w]),
             # routemodes: the crossing track where Place › Line put it (19.0 mm, 17.8 … 25.4 mm), the first piece
             # from the GND pad, the Stop At First Obstacle piece (its end x is checked below)
             "routemodes": (lambda a: a == 8, [_q42_i(7480315, 7007874, 7480315, 10000000, 100000), _q42_i(5700000, 6000000, 5700000) + _q42_any(1) + _q42_w, _q42_i(5708661, 8503937) + _q42_any(1) + _q42_i(8503937, 100000)]),
             # gloss: the ONE track Gloss Selected put between the ends of the detour's outer tracks (29 → 36 mm at
             # y = 28 mm, width 0.254 mm) and the GND track from the pad at the width Retrace Selected gave it (0.508 mm); 5 added
             # since Q-102 (Place › Line no longer leaves a 1-unit jog at the 45° corners of the detour; the glossed track is
             # level now: y = 11023622 at both ends)
             "gloss": (lambda a: a == 5, [_q42_i(11417323, 11023622, 14173228, 11023622, 100000), _q42_i(5700000, 6000000, 5700000, 8495276, 200000)]),
             # loopremoval: the script ends with loop removal OFF – the old SIG track (pad → via) is in the file
             # beside the piece of the second re-route that starts at the clicked corner (20, 17) mm; that the
             # track WAS removed and came back by undo is shown by the script's own steps. 3 added since Q-178: the
             # re-route's first stretch from the pad ran ON the old track (630 → 718 mil at y = 600 mil, same net and
             # width) – it is no longer placed a second time; the route goes on from the old track at 718 mil
             "loopremoval": (lambda a: a == 3, [_q42_i(6300000, 6000000, 10000000, 6000000, 100000), _q42_i(7874016, 6692913) + _q42_any(2) + _q42_w]),
             # follow: the GND track placed along the SIG track (y = 600 mil, 10 mil wide): from x = 18 to 24 mm at
             # y = 620.0002 mil – two half widths + the 10 mil clearance (+ 0.5 nm) above it
             "follow": (lambda a: a == 4, [_q42_i(7086614, 6200002, 9448819, 6200002, 100000)]),
             # autotune: the GND track from the pad became a pattern (10 pieces; its first piece still starts at the
             # pad); the report page is checked below
             "autotune": (lambda a: a == 10, [_q42_i(5700000, 6000000, 5700000) + _q42_any(1) + _q42_w])}
q42_rep = {}
q42_ok = True
for _n, _u in _q42.items():
    _done = _u.get("ok") is True and _u.get("steps_done") == _u.get("steps_total")
    _saved, _added = True, None
    if _n in _q42_want:
        _b = open(os.path.join(sys.argv[6], "sample_" + _n, "Demo.PcbDoc"), "rb").read()
        _m = [_re.search(r"(\d+) added", x.get("detail", "")) for x in _u.get("steps", []) if x["path"].startswith("Messages: Saved")]
        _added = int(_m[-1].group(1)) if _m and _m[-1] else -1
        _saved = _q42_want[_n][0](_added) and all(_re.search(_p, _b, _re.S) for _p in _q42_want[_n][1])
        if _n in ("pairarc", "tunepairarc"):
            # the arcs of the two members went into a new Arcs6 storage (the fresh sample has none)
            _saved = _saved and (_arcs6 in _b) and (_arcs6 not in _ta0)
    _pv = (_u.get("extra") or {}).get("preview_ms") or {}
    for _k, _v in sorted(_pv.items()):
        print("Q-042 preview %-9s %-10s %4d updates  p50 %7.3f ms  p95 %7.3f ms  max %7.3f ms" % (_n, _k, _v["updates"], _v["p50_ms"], _v["p95_ms"], _v["max_ms"]), file=sys.stderr)
    # every script that runs a router session reports its preview times (matched only opens a window)
    _timed = bool(_pv) or _n == "matched"
    q42_rep[_n] = {"ok": _u.get("ok"), "steps": f"{_u.get('steps_done')}/{_u.get('steps_total')}", "added": _added, "saved_ok": _saved, "preview_ms": _pv}
    print("Q-042", _n, _done, "saved", _saved, "added", _added, file=sys.stderr)
    q42_ok = q42_ok and _done and _saved and _timed
# Q-051 spec §2: the Stop At First Obstacle head ends at the clearance (0.254 mm) in front of the crossing track
# (centre x = 19.0 mm, both tracks 0.254 mm wide) – never closer, at most the file-grid snap and 20 µm further
_q51_m = _re.search(_q42_i(5708661, 8503937) + b"(.{4})" + _q42_i(8503937, 100000), open(os.path.join(sys.argv[6], "sample_routemodes", "Demo.PcbDoc"), "rb").read(), _re.S)
_q51_gap = (19.0 - 0.254 - _st.unpack("<i", _q51_m.group(1))[0] * 0.00000254) if _q51_m else -1.0
q51_stop_ok = 0.25399 <= _q51_gap <= 0.2741
print("Q-051 stop-at-first gap %.4f mm" % _q51_gap, q51_stop_ok, file=sys.stderr)
# Q-051 spec §6: Automatic Length Tuning wrote its report page into the project's output folder, with the GND row
_q51_rep = os.path.join(sys.argv[6], "sample_autotune", "Project Outputs for Demo", "Length Tuning Report - Demo.html")
q51_report_ok = os.path.isfile(_q51_rep) and "<td>GND</td>" in open(_q51_rep, encoding="utf-8").read()
print("Q-051 length tuning report", q51_report_ok, file=sys.stderr)
# Q-127: the matched script made a Matched Lengths rule in the rules editor and saved – the file holds the record with
# the keys measured in RefEDA (N-046): RULEKIND=MatchedLengths, the typed tolerance, the factory check flags
_q127_b = _cfb_stream(os.path.join(sys.argv[6], "sample_matched", "Demo.PcbDoc"), "Rules6/Data")
q127_ok = all(_x in _q127_b for _x in (b"RULEKIND=MatchedLengths|", b"|TOLERANCE=123mil|CHECKNETSINDIFFPAIR=FALSE|CHECKDIFFPAIRVSDIFFPAIR=TRUE|", b"SCOPE1EXPRESSION=InNet('SIG') Or InNet('GND')|"))
print("Q-127 matched rule saved", q127_ok, file=sys.stderr)
sheets_ok = sheets_ok and route_budget_ok and q42_ok and q51_stop_ok and q51_report_ok and q127_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and route_budget_ok and q42_ok and q51_stop_ok and q51_report_ok and q127_ok")
udd = json.load(open(os.path.join(sys.argv[6], "ui_script_dockdrop.json")))
sheets_ok = sheets_ok and udd.get("ok") is True and udd.get("steps_done") == udd.get("steps_total")
note_sheets("install_test.sh sheets_ok = sheets_ok and udd.get(\"ok\") is True and udd.get(\"steps_done\") == udd.get(\"steps_total\")")
udoc = json.load(open(os.path.join(sys.argv[6], "ui_script_docdrop.json")))
sheets_ok = sheets_ok and udoc.get("ok") is True and udoc.get("steps_done") == udoc.get("steps_total")
note_sheets("install_test.sh sheets_ok = sheets_ok and udoc.get(\"ok\") is True and udoc.get(\"steps_done\") == udoc.get(\"steps_total\")")
ushd = json.load(open(os.path.join(sys.argv[6], "ui_script_sheetdoc.json")))
utfr = json.load(open(os.path.join(sys.argv[6], "ui_script_tframe.json")))
_tf = open(os.path.join(sys.argv[6], "sample_tframe", "Child.SchDoc"), "rb").read()
_tf_rec = next((r for r in _tf.split(b"|RECORD=28|")[1:2]), b"").split(b"\x00")[0]
tframe_ok = b"ClipToRect=T" in _tf_rec and b"WordWrap=T" in _tf_rec
sheets_ok = sheets_ok and utfr.get("ok") is True and utfr.get("steps_done") == utfr.get("steps_total") and tframe_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and utfr.get(\"ok\") is True and utfr.get(\"steps_done\") == utfr.get(\"steps_total\") and tfr")
utfe = json.load(open(os.path.join(sys.argv[6], "ui_script_tfedit.json")))
_tfe = open(os.path.join(sys.argv[6], "sample_tfedit", "Child.SchDoc"), "rb").read()
_tfe_rec = next((r for r in _tfe.split(b"|RECORD=28|")[1:2]), b"").split(b"\x00")[0]
tfedit_ok = all(x in _tfe_rec for x in (b"Text=Edited~1second", b"Corner.X=850", b"Location.Y=280", b"Alignment=1"))
sheets_ok = sheets_ok and utfe.get("ok") is True and utfe.get("steps_done") == utfe.get("steps_total") and tfedit_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and utfe.get(\"ok\") is True and utfe.get(\"steps_done\") == utfe.get(\"steps_total\") and tfe")
upf = json.load(open(os.path.join(sys.argv[6], "ui_script_placeframe.json")))
_pf = open(os.path.join(sys.argv[6], "sample_placeframe", "Child.SchDoc"), "rb").read()
_pf_recs = [r.split(b"\x00")[0] for r in _pf.split(b"|RECORD=28|")[1:]]
_pf_has = lambda keys: any(all(k in r for k in keys) for r in _pf_recs)
placeframe_ok = len(_pf_recs) == 3 and _pf_has((b"Location.X=100|", b"Location.Y=450|", b"Corner.X=250|", b"Corner.Y=500|", b"IsSolid=T|", b"Text=Type @ to refer to a designator", b"Alignment=1")) and _pf_has((b"Location.X=400|", b"Location.Y=550|", b"Corner.X=550|", b"Corner.Y=600|"))
sheets_ok = sheets_ok and upf.get("ok") is True and upf.get("steps_done") == upf.get("steps_total") and placeframe_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and upf.get(\"ok\") is True and upf.get(\"steps_done\") == upf.get(\"steps_total\") and placef")
udt = json.load(open(os.path.join(sys.argv[6], "ui_script_drawtools.json")))
_dt = open(os.path.join(sys.argv[6], "sample_drawtools", "Child.SchDoc"), "rb").read()
_dt_found = [any(all(k in r.split(b"\x00")[0] + b"|" for k in keys) for r in _dt.split(rec)[1:]) for rec, keys in ((b"|RECORD=14|", (b"Location.X=100|", b"Location.Y=450|", b"Corner.X=200|", b"Corner.Y=500|")), (b"|RECORD=8|", (b"Location.X=300|", b"Location.Y=500|", b"Radius=50|", b"SecondaryRadius=30|")), (b"|RECORD=6|", (b"LocationCount=3|", b"X1=400|", b"Y2=600|", b"X3=500|", b"Y3=650|")), (b"|RECORD=7|", (b"LocationCount=3|", b"IsSolid=T")), (b"|RECORD=12|", (b"Radius=40|", b"StartAngle=0.000|", b"EndAngle=90.000|")))]
drawtools_ok = all(_dt_found)
sheets_ok = sheets_ok and udt.get("ok") is True and udt.get("steps_done") == udt.get("steps_total") and drawtools_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and udt.get(\"ok\") is True and udt.get(\"steps_done\") == udt.get(\"steps_total\") and drawto")
uve = json.load(open(os.path.join(sys.argv[6], "ui_script_vertexedit.json")))
_ve = open(os.path.join(sys.argv[6], "sample_vertexedit", "Child.SchDoc"), "rb").read()
_ve_found = [any(all(k in r.split(b"\x00")[0] + b"|" for k in keys) for r in _ve.split(rec)[1:]) for rec, keys in ((b"|RECORD=6|", (b"X1=400|", b"X2=500|", b"Y2=700|", b"X3=600|")), (b"|RECORD=7|", (b"X1=50|", b"Y1=550|", b"X2=300|", b"X3=150|", b"Y3=650|")))]
vertexedit_ok = all(_ve_found)
sheets_ok = sheets_ok and uve.get("ok") is True and uve.get("steps_done") == uve.get("steps_total") and vertexedit_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and uve.get(\"ok\") is True and uve.get(\"steps_done\") == uve.get(\"steps_total\") and vertex")
uip = json.load(open(os.path.join(sys.argv[6], "ui_script_inplace.json")))
_ip = open(os.path.join(sys.argv[6], "sample_inplace", "Child.SchDoc"), "rb").read()
_ip_found = [any(k in r.split(b"\x00")[0] + b"|" for r in _ip.split(rec)[1:]) for rec, k in ((b"|RECORD=18|", b"Name=SIG_OUT|"), (b"|RECORD=34|", b"Text=R7|"))]
inplace_ok = all(_ip_found)
sheets_ok = sheets_ok and uip.get("ok") is True and uip.get("steps_done") == uip.get("steps_total") and inplace_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and uip.get(\"ok\") is True and uip.get(\"steps_done\") == uip.get(\"steps_total\") and inplac")
uts = json.load(open(os.path.join(sys.argv[6], "ui_script_tsprops.json")))
_ts = open(os.path.join(sys.argv[6], "sample_tsprops", "Child.SchDoc"), "rb").read()
_ts_rec = next((r.split(b"\x00")[0] + b"|" for r in _ts.split(b"|RECORD=34|")[1:2]), b"")
tsprops_ok = b"Orientation=1|" in _ts_rec and b"Justification=8|" in _ts_rec and b"Text=R1|" in _ts_rec
sheets_ok = sheets_ok and uts.get("ok") is True and uts.get("steps_done") == uts.get("steps_total") and tsprops_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and uts.get(\"ok\") is True and uts.get(\"steps_done\") == uts.get(\"steps_total\") and tsprop")
ucl = json.load(open(os.path.join(sys.argv[6], "ui_script_close.json")))
_cl = open(os.path.join(sys.argv[6], "sample_close", "Child.SchDoc"), "rb").read()
_cl_rec = next((r for r in _cl.split(b"|RECORD=28|")[1:2]), b"").split(b"\x00")[0]
close_ok = b"Location.X=650" in _cl_rec and b"Corner.X=850" in _cl_rec
sheets_ok = sheets_ok and ucl.get("ok") is True and ucl.get("steps_done") == ucl.get("steps_total") and close_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and ucl.get(\"ok\") is True and ucl.get(\"steps_done\") == ucl.get(\"steps_total\") and close_")
umt = json.load(open(os.path.join(sys.argv[6], "ui_script_middletab.json")))
_mt = open(os.path.join(sys.argv[6], "sample_middletab", "Child.SchDoc"), "rb").read()
_mt_rec = next((r for r in _mt.split(b"|RECORD=28|")[1:2]), b"").split(b"\x00")[0]
middletab_ok = b"Location.X=650" in _mt_rec and b"Corner.X=850" in _mt_rec
sheets_ok = sheets_ok and umt.get("ok") is True and umt.get("steps_done") == umt.get("steps_total") and middletab_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and umt.get(\"ok\") is True and umt.get(\"steps_done\") == umt.get(\"steps_total\") and middle")
sheets_ok = sheets_ok and ushd.get("ok") is True and ushd.get("steps_done") == ushd.get("steps_total")
note_sheets("install_test.sh sheets_ok = sheets_ok and ushd.get(\"ok\") is True and ushd.get(\"steps_done\") == ushd.get(\"steps_total\")")
uab = json.load(open(os.path.join(sys.argv[6], "ui_script_activebar.json")))
_tab = open(os.path.join(sys.argv[6], "sample_abar", "Top.SchDoc"), "rb").read()
abar_bus = [m.group().decode() for m in _re.finditer(rb"\|RECORD=26\|[^\x00]*", _tab)]
abar_ok = len(abar_bus) == 1 and "|X1=500|Y1=400|" in abar_bus[0] + "|"
sheets_ok = sheets_ok and uab.get("ok") is True and uab.get("steps_done") == uab.get("steps_total") and abar_ok
note_sheets("install_test.sh sheets_ok = sheets_ok and uab.get(\"ok\") is True and uab.get(\"steps_done\") == uab.get(\"steps_total\") and abar_o")
# R4 slices 1–2: every output menu writes files in the installed binary
outs = sp["edit"].get("outputs") or {}
sheets_ok = sheets_ok and len(outs) == 10 and all(v > 0 for v in outs.values()) and outs.get("Gerber Files + NC Drill", 0) >= 10
note_sheets("install_test.sh sheets_ok = sheets_ok and len(outs) == 10 and all(v > 0 for v in outs.values()) and outs.get(\"Gerber Files + N")
# R4: Bill of Materials – All Variants (no variations + 2 variants, each BOM different: not fitted / alternate part)
sheets_ok = sheets_ok and (sp["edit"].get("bom_variants") or {}).get("csv") == 3 and sp["edit"]["bom_variants"].get("distinct") == 3
note_sheets("install_test.sh sheets_ok = sheets_ok and (sp[\"edit\"].get(\"bom_variants\") or {}).get(\"csv\") == 3 and sp[\"edit\"][\"bom_variants\"")
sheets_ok = sheets_ok and len(board) == 1 and {"Top Layer", "Multi-Layer", "Top Overlay"} <= set(board[0].get("layer_tabs") or []) and board[0].get("active_layer") == "Top Layer"
note_sheets("install_test.sh sheets_ok = sheets_ok and len(board) == 1 and {\"Top Layer\", \"Multi-Layer\", \"Top Overlay\"} <= set(board[0].get(")
need_menus = ["File", "Edit", "View", "Project", "Place", "Design", "Tools", "Reports", "Window", "Help"]
need_panels = {"Projects", "Properties", "Messages", "Start"}
ok = s.get("ok") and s["menus"] == need_menus and need_panels <= set(s["panels"]) and sheets_ok
print(json.dumps({"ok": bool(ok), "route_budget": rb, "ui_script_q42": q42_rep, "sheets_first_false": (sheets_why or [""])[0], "installer_bytes": int(sys.argv[2]), "launch_to_exit_ms": int(sys.argv[3]),
                  "installed_binary": sys.argv[4], "open_usability": {"quoted": oq.get("ok"), "folder": of.get("ok"),
                  "missing_error": om.get("open_error")}, "ui_script": {"ok": ui.get("ok"), "steps": f"{ui.get('steps_done')}/{ui.get('steps_total')}",
                  "paths": [x["path"] for x in ui.get("steps", [])]}, "ui_script_edit": {"ok": ue.get("ok"),
                  "steps": f"{ue.get('steps_done')}/{ue.get('steps_total')}", "sheet_saved": saved,
                  "paths": [x["path"] for x in ue.get("steps", [])]}, "ui_script_board": {"ok": ub.get("ok"),
                  "steps": f"{ub.get('steps_done')}/{ub.get('steps_total')}", "paths": [x["path"] for x in ub.get("steps", [])],
                  "saved": (ub.get("steps") or [{}])[-2].get("detail", "")[-90:]}, "ui_script_tune": {"ok": ut.get("ok"), "steps": f"{ut.get('steps_done')}/{ut.get('steps_total')}",
                  "tuned": next((x["detail"] for x in ut.get("steps", []) if x["path"] == "Messages: tuned length"), ""),
                  "paths": [x["path"] for x in ut.get("steps", [])]}, "ui_script_start": {"ok": us.get("ok"), "steps": f"{us.get('steps_done')}/{us.get('steps_total')}"}, "ui_script_repour_sel": {"ok": urs.get("ok"), "steps": f"{urs.get('steps_done')}/{urs.get('steps_total')}", "board_saved": repsel_ok}, "ui_script_arc": {"ok": uar.get("ok"), "steps": f"{uar.get('steps_done')}/{uar.get('steps_total')}", "arcs6_storage_written": arc_ok}, "ui_script_flip": {"ok": ufl.get("ok"), "steps": f"{ufl.get('steps_done')}/{ufl.get('steps_total')}", "layer_bottom_records_before_after": flip_saved, "saved_ok": flip_ok}, "ui_script_props": {"ok": upr.get("ok"), "steps": f"{upr.get('steps_done')}/{upr.get('steps_total')}", "saved_records": props_saved, "saved_ok": props_ok}, "ui_script_lockpad": {"ok": ulp2.get("ok"), "steps": f"{ulp2.get('steps_done')}/{ulp2.get('steps_total')}", "found_unlockedbit": lockpad_saved, "saved_ok": lockpad_ok}, "ui_script_nudge": {"ok": unu.get("ok"), "steps": f"{unu.get('steps_done')}/{unu.get('steps_total')}", "saved": nudge_saved, "saved_ok": nudge_ok}, "ui_script_locked": {"ok": ulk.get("ok"), "steps": f"{ulk.get('steps_done')}/{ulk.get('steps_total')}", "r1_records_locked_at600": locked_saved, "saved_ok": locked_ok}, "ui_script_titleblock": {"ok": utb.get("ok"), "steps": f"{utb.get('steps_done')}/{utb.get('steps_total')}"}, "ui_script_mention": {"ok": umen.get("ok"), "steps": f"{umen.get('steps_done')}/{umen.get('steps_total')}", "detail": next((x["detail"] for x in umen.get("steps", []) if x["path"].startswith("mention frame")), "")}, "ui_script_dockdrop": {"ok": udd.get("ok"), "steps": f"{udd.get('steps_done')}/{udd.get('steps_total')}"}, "ui_script_docdrop": {"ok": udoc.get("ok"), "steps": f"{udoc.get('steps_done')}/{udoc.get('steps_total')}"}, "ui_script_sheetdoc": {"ok": ushd.get("ok"), "steps": f"{ushd.get('steps_done')}/{ushd.get('steps_total')}"}, "ui_script_tframe": {"ok": utfr.get("ok"), "steps": f"{utfr.get('steps_done')}/{utfr.get('steps_total')}", "saved_clip_on_wrap_kept": tframe_ok}, "ui_script_tfedit": {"ok": utfe.get("ok"), "steps": f"{utfe.get('steps_done')}/{utfe.get('steps_total')}", "saved_text_size_alignment": tfedit_ok}, "ui_script_placeframe": {"ok": upf.get("ok"), "steps": f"{upf.get('steps_done')}/{upf.get('steps_total')}", "frames_saved": len(_pf_recs), "saved_ok": placeframe_ok}, "ui_script_drawtools": {"ok": udt.get("ok"), "steps": f"{udt.get('steps_done')}/{udt.get('steps_total')}", "rect_ellipse_line_polygon_arc_saved": _dt_found, "saved_ok": drawtools_ok}, "ui_script_vertexedit": {"ok": uve.get("ok"), "steps": f"{uve.get('steps_done')}/{uve.get('steps_total')}", "line_polygon_saved": _ve_found, "saved_ok": vertexedit_ok}, "ui_script_inplace": {"ok": uip.get("ok"), "steps": f"{uip.get('steps_done')}/{uip.get('steps_total')}", "port_designator_saved": _ip_found, "saved_ok": inplace_ok}, "ui_script_fillprops": {"ok": ufp.get("ok"), "steps": f"{ufp.get('steps_done')}/{ufp.get('steps_total')}", "record_corners_rotation30": len(fillprops_found), "saved_ok": fillprops_ok}, "ui_script_strprops": {"ok": usp.get("ok"), "steps": f"{usp.get('steps_done')}/{usp.get('steps_total')}", "record_height80_rot90_mirror": len(strprops_found), "saved_ok": strprops_ok}, "ui_script_strkeys": {"ok": usk.get("ok"), "steps": f"{usk.get('steps_done')}/{usk.get('steps_total')}", "record_rot90_mirror": len(strkeys_found), "saved_ok": strkeys_ok}, "ui_script_strinplace": {"ok": uspi.get("ok"), "steps": f"{uspi.get('steps_done')}/{uspi.get('steps_total')}", "saved_ok": strinplace_ok}, "ui_script_polydel": {"ok": upd8.get("ok"), "steps": f"{upd8.get('steps_done')}/{upd8.get('steps_total')}", "saved_ok": polydel_ok}, "ui_script_stamp": {"ok": ust2.get("ok"), "steps": f"{ust2.get('steps_done')}/{ust2.get('steps_total')}", "saved_y_mil": stamp_saved, "saved_ok": stamp_ok}, "ui_script_compclip": {"ok": ucc.get("ok"), "steps": f"{ucc.get('steps_done')}/{ucc.get('steps_total')}", "saved_ok": compclip_ok}, "ui_script_fillresize": {"ok": ufr.get("ok"), "steps": f"{ufr.get('steps_done')}/{ufr.get('steps_total')}", "record_corners": len(fillresize_found), "saved_ok": fillresize_ok}, "ui_script_fillresizerot": {"ok": ufrr.get("ok"), "steps": f"{ufrr.get('steps_done')}/{ufrr.get('steps_total')}", "record_corners": len(fillresizerot_found), "saved_ok": fillresizerot_ok}, "ui_script_freemove": {"ok": ufm.get("ok"), "steps": f"{ufm.get('steps_done')}/{ufm.get('steps_total')}", "moved_saved_old_gone": freemove_found, "saved_ok": freemove_ok}, "ui_script_placefill": {"ok": upfl.get("ok"), "steps": f"{upfl.get('steps_done')}/{upfl.get('steps_total')}", "fills_saved": placefill_found, "saved_ok": placefill_ok}, "ui_script_placestring": {"ok": upst.get("ok"), "steps": f"{upst.get('steps_done')}/{upst.get('steps_total')}", "strings_saved": placestring_saved, "saved_ok": placestring_ok}, "ui_script_placeregion": {"ok": uprg.get("ok"), "steps": f"{uprg.get('steps_done')}/{uprg.get('steps_total')}", "props_corner_pasted": placeregion_saved, "saved_ok": placeregion_ok}, "ui_script_cavity": {"ok": ucav.get("ok"), "steps": f"{ucav.get('steps_done')}/{ucav.get('steps_total')}", "kind4_cavityheight10_saved": cavity_saved, "saved_ok": cavity_ok}, "ui_script_placepolygon": {"ok": uppl.get("ok"), "steps": f"{uppl.get('steps_done')}/{uppl.get('steps_total')}", "polygons_names_nonet_subpoly0": placepolygon_saved, "saved_ok": placepolygon_ok}, "ui_script_dialogs": {"ok": udl.get("ok"), "steps": f"{udl.get('steps_done')}/{udl.get('steps_total')}"}, "ui_script_selfilter": {"ok": usf.get("ok"), "steps": f"{usf.get('steps_done')}/{usf.get('steps_total')}"}, "ui_script_findsim": {"ok": ufsim.get("ok"), "steps": f"{ufsim.get('steps_done')}/{ufsim.get('steps_total')}", "part_drawn_last_saved": findsim_ok}, "ui_script_selpersist1": {"ok": usp1.get("ok"), "steps": f"{usp1.get('steps_done')}/{usp1.get('steps_total')}", "wires_off_stored": selpersist_ok}, "ui_script_selpersist2": {"ok": usp2.get("ok"), "steps": f"{usp2.get('steps_done')}/{usp2.get('steps_total')}"}, "ui_script_multiprops": {"ok": ump.get("ok"), "steps": f"{ump.get('steps_done')}/{ump.get('steps_total')}", "multi_7_multi_s_saved": multiprops_saved}, "ui_script_placetabsch": {"ok": upts.get("ok"), "steps": f"{upts.get('steps_done')}/{upts.get('steps_total')}", "saved_ok": placetabsch_ok}, "ui_script_placetab": {"ok": upt.get("ok"), "steps": f"{upt.get('steps_done')}/{upt.get('steps_total')}", "saved_ok": placetab_ok}, "ui_script_placetabp": {"ok": uptp.get("ok"), "steps": f"{uptp.get('steps_done')}/{uptp.get('steps_total')}", "saved_ok": placetabp_ok}, "ui_script_partkeys": {"ok": upk.get("ok"), "steps": f"{upk.get('steps_done')}/{upk.get('steps_total')}", "saved_ok": partkeys_ok}, "ui_script_placetabd": {"ok": uptd.get("ok"), "steps": f"{uptd.get('steps_done')}/{uptd.get('steps_total')}", "rect_line_entry_saved": placetabd_saved, "saved_ok": placetabd_ok}, "ui_script_placetabw": {"ok": uptw.get("ok"), "steps": f"{uptw.get('steps_done')}/{uptw.get('steps_total')}", "wire_bus_sheets_frame_saved": placetabw_saved, "saved_ok": placetabw_ok}, "ui_script_placetabs": {"ok": upts5.get("ok"), "steps": f"{upts5.get('steps_done')}/{upts5.get('steps_total')}", "arc_fill_saved": placetabs_saved, "saved_ok": placetabs_ok}, "ui_script_placetabb": {"ok": uptb.get("ok"), "steps": f"{uptb.get('steps_done')}/{uptb.get('steps_total')}", "via_track_saved": placetabb_saved, "saved_ok": placetabb_ok}, "ui_script_placedim": {"ok": upd.get("ok"), "steps": f"{upd.get('steps_done')}/{upd.get('steps_total')}", "dims_vertical_noobject": placedim_saved, "saved_ok": placedim_ok}, "ui_script_tsprops": {"ok": uts.get("ok"), "steps": f"{uts.get('steps_done')}/{uts.get('steps_total')}", "designator_rotated_justified_saved": tsprops_ok}, "ui_script_close": {"ok": ucl.get("ok"), "steps": f"{ucl.get('steps_done')}/{ucl.get('steps_total')}", "saved_after_prompt": close_ok}, "ui_script_middletab": {"ok": umt.get("ok"), "steps": f"{umt.get('steps_done')}/{umt.get('steps_total')}", "saved_after_prompt": middletab_ok}, "ui_script_palette": {"ok": upl.get("ok"), "steps": f"{upl.get('steps_done')}/{upl.get('steps_total')}"}, "ui_script_messages": {"ok": umsg.get("ok"), "steps": f"{umsg.get('steps_done')}/{umsg.get('steps_total')}"}, "ui_script_fpwizard": {"ok": ufw.get("ok"), "steps": f"{ufw.get('steps_done')}/{ufw.get('steps_total')}", "footprints_saved": fpw_saved, "saved_ok": fpw_ok}, "ui_script_view3d": {"ok": uv3.get("ok"), "steps": f"{uv3.get('steps_done')}/{uv3.get('steps_total')}", "scene": next((x["detail"][-90:] for x in uv3.get("steps", []) if x["path"].startswith("3D view: board")), "")}, "ui_script_toast": {"ok": utst.get("ok"), "steps": f"{utst.get('steps_done')}/{utst.get('steps_total')}"}, "ui_script_openfolder": {"ok": uof.get("ok"), "skipped": uof.get("skipped"), "steps": f"{uof.get('steps_done')}/{uof.get('steps_total')}", "portal_received": of_folders, "expected": _of_want, "helper_program_started": of_helper, "check_ok": of_ok}, "ui_script_layersets": {"ok": ulset.get("ok"), "steps": f"{ulset.get('steps_done')}/{ulset.get('steps_total')}"}, "ui_script_routepanel": {"ok": urp.get("ok"), "steps": f"{urp.get('steps_done')}/{urp.get('steps_total')}"}, "ui_script_status": {"ok": ust.get("ok"), "steps": f"{ust.get('steps_done')}/{ust.get('steps_total')}"}, "ui_script_activebar": {"ok": uab.get("ok"), "steps": f"{uab.get('steps_done')}/{uab.get('steps_total')}", "bus_saved": abar_bus}, "ui_script_theme": {"ok": uth.get("ok"), "steps": f"{uth.get('steps_done')}/{uth.get('steps_total')}", "brand_icons_installed": brand_icons}, "ui_script_nodialog": {"ok": und.get("ok"), "steps": f"{und.get('steps_done')}/{und.get('steps_total')}", "helper_program_started": nodialog_helper}, "ui_script_tdrag": {"ok": utd.get("ok"), "steps": f"{utd.get('steps_done')}/{utd.get('steps_total')}", "saved": tdrag_saved, "saved_ok": tdrag_ok}, "ui_script_lockprim": {"ok": ulp.get("ok"), "steps": f"{ulp.get('steps_done')}/{ulp.get('steps_total')}", "track_found_locked_moved": lockprim_saved, "saved_ok": lockprim_ok}, "ui_script_bprops": {"ok": ubp.get("ok"), "steps": f"{ubp.get('steps_done')}/{ubp.get('steps_total')}", "x700_track_via_found": bprops_saved, "saved_ok": bprops_ok}, "ui_script_keys": {"ok": uks.get("ok"), "steps": f"{uks.get('steps_done')}/{uks.get('steps_total')}", "saved_records": keys_saved, "saved_ok": keys_ok, "paths": [x["path"] for x in uks.get("steps", [])]}, "ui_script_bus": {"ok": ubs.get("ok"), "steps": f"{ubs.get('steps_done')}/{ubs.get('steps_total')}", "saved_records": bus_saved + bentry_saved, "saved_ok": bus_ok}, "ui_script_pin": {"ok": upn.get("ok"), "steps": f"{upn.get('steps_done')}/{upn.get('steps_total')}", "name_designator_saved_old_left": pin_saved, "saved_ok": pin_ok}, "ui_script_kinds": {"ok": uki.get("ok"), "steps": f"{uki.get('steps_done')}/{uki.get('steps_total')}", "saved_records": kinds_saved, "saved_ok": kinds_ok}, "ui_script_wire": {"ok": uw.get("ok"), "steps": f"{uw.get('steps_done')}/{uw.get('steps_total')}", "saved_record": wire_saved, "saved_ok": wire_ok}, "ui_script_entry": {"ok": un.get("ok"), "steps": f"{un.get('steps_done')}/{un.get('steps_total')}", "saved_record": entry_saved, "saved_ok": entry_ok}, "ui_script_zoom": {"ok": uz.get("ok"), "steps": f"{uz.get('steps_done')}/{uz.get('steps_total')}", "details": [x["detail"] for x in uz.get("steps", []) if "drawn" in x["path"]]}, "ui_script_layout": {"ok": uy.get("ok"), "steps": f"{uy.get('steps_done')}/{uy.get('steps_total')}", "paths": [x["path"] for x in uy.get("steps", [])]}, "ui_script_pair": {"ok": up.get("ok"), "steps": f"{up.get('steps_done')}/{up.get('steps_total')}",
                  "saved": next((x["detail"][-80:] for x in up.get("steps", []) if x["path"].startswith("Messages: Saved")), ""),
                  "paths": [x["path"] for x in up.get("steps", [])]}, "ui_script_library": {"ok": ul.get("ok"),
                  "steps": f"{ul.get('steps_done')}/{ul.get('steps_total')}", "libraries_changed": libs_changed,
                  "paths": [x["path"] for x in ul.get("steps", [])]}, "smoke": s, "project_smoke": sp}, indent=1))
sys.exit(0 if ok else 1)
PY
cat "$out/install_test.json"
command -v tracetium >/dev/null && { echo "uninstall left the binary"; exit 1; } || echo "uninstalled: OK"
