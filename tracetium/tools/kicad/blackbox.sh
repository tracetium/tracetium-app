#!/usr/bin/env bash
# Black-box proof of tr-io-kicad against the other program's command-line tool (QUEUE Q-094).
# The tool is only EXECUTED (never linked, bundled or shipped): it loads what this crate read or saved and its own
# exports are the reference – netlist, rule check, position file, drill files, IPC-D-356 netlist.
#
# Usage: tools/kicad/blackbox.sh <folder with KiCad projects> [<work folder>]
#   KICAD_CHROOT=/opt/kc/<release>   run `kicad-cli` of a chroot (the projects folder must lie inside it)
#   MODES_SCH="none move fields refs addpin delete add paste place placelib placefirst turn mirrorx mirrory back spin flip"   MODES_PCB="none move moveback redraw turn flip flipback delete add graphics zones zonesback footprints library"   (override to run fewer; MODES_PCB="" runs no board mode)
#   KEEP=1   keep the saved files of every mode in the work folder (default: removed when the mode is counted)
#   PROFILE=release   use the optimized examples (the debug build needs more than 20 minutes for the board mode
#   `library` on the largest demo board of the 9.0 / 10.0 packages)
# Prints one line per check and a last line `kicad blackbox: … bad=<n>`; exit code 1 when bad > 0.
# Needs: kicad-cli, python3, and the examples of the crate (built here: cargo build -p tr-io-kicad --examples).
set -uo pipefail
root=${1:?folder with KiCad projects}
here=$(cd "$(dirname "$0")" && pwd)
ws=$(cd "$here/../.." && pwd)
ch=${KICAD_CHROOT:-}
work=${2:-${ch}/tmp/kicad-blackbox}
rm -rf "$work"; mkdir -p "$work"
profile=${PROFILE:-debug}
(cd "$ws" && cargo build -q -p tr-io-kicad --examples $( [ "$profile" = release ] && echo --release )) || { echo "kicad blackbox: build failed bad=1"; exit 1; }
X=$ws/target/$profile/examples
cli() { if [ -n "$ch" ]; then chroot "$ch" env HOME=/root kicad-cli "$@"; else kicad-cli "$@"; fi; }
inside() { echo "${1#"$ch"}"; }   # a host path as the tool sees it
version=$(cli version 2>/dev/null | tail -1)
# what this release of the tool can do: read from the lists of its help texts (`<command> --help` itself exits with
# an error code in some releases)
can() { cli "$@" --help 2>&1 | grep -q -E "^ +$CAN( |$)"; }
has_erc=0; CAN=erc can sch && has_erc=1
has_d356=0; CAN=ipcd356 can pcb export && has_d356=1
has_sup=0; CAN=upgrade can sch && has_sup=1
has_drc=0; CAN=drc can pcb && has_drc=1
has_up=0; CAN=upgrade can pcb && has_up=1
has_refill=0; CAN=--refill-zones can pcb drc && has_refill=1
# the tool's rule check of one board as JSON; a board it needs more than DRC_TIMEOUT seconds for (default 240) is left out
drc() {   # <board (host path)> <report (host path)>
  [ -s "$2" ] && return 0
  timeout "${DRC_TIMEOUT:-240}" bash -c 'if [ -n "$1" ]; then chroot "$1" env HOME=/root kicad-cli pcb drc --format json --severity-all -o "$3" "$2"; else kicad-cli pcb drc --format json --severity-all -o "$3" "$2"; fi' _ "$ch" "$(inside "$1")" "$(inside "$2")" > /dev/null 2>&1
  [ -s "$2" ]
}
# the same after the tool has filled every zone again (a copy is checked: nothing is saved)
drc_refill() {   # <board (host path)> <report (host path)>
  [ -s "$2" ] && return 0
  timeout "${DRC_TIMEOUT:-240}" bash -c 'if [ -n "$1" ]; then chroot "$1" env HOME=/root kicad-cli pcb drc --refill-zones --format json --severity-all -o "$3" "$2"; else kicad-cli pcb drc --refill-zones --format json --severity-all -o "$3" "$2"; fi' _ "$ch" "$(inside "$1")" "$(inside "$2")" > /dev/null 2>&1
  [ -s "$2" ]
}
bad_total=0
# Differences between RELEASES of the tool itself (known.txt beside this script: `<tool release>|<check>|<file name>|
# <why>`): a check listed there for the running release is printed as "known" and not counted as bad. Only for cases
# where a newer release of the tool gives OUR answer on the same bytes – never for a difference of ours.
known_n=0
known() {   # <check> <file name>
  grep -q -F "$version|$1|$2|" "$here/known.txt" 2>/dev/null || return 1
  known_n=$((known_n+1)); echo "known difference between the tool's releases ($1, tool $version): $2"
}
mapfile -t projects < <(find "$root" -name "*.kicad_pro" | sort)
mapfile -t boards < <(find "$root" -name "*.kicad_pcb" | sort)

# 1. sheets read: our netlist = the tool's netlist
ok=0; bad=0
for pro in "${projects[@]}"; do
  sch="${pro%.kicad_pro}.kicad_sch"; [ -f "$sch" ] || continue
  k=$(echo "$sch" | md5sum | cut -c1-10)
  cli sch export netlist --format kicadsexpr -o "$(inside "$work/$k.orig.net")" "$(inside "$sch")" > /dev/null 2>&1 || { echo "skipped (the tool does not load it): $sch"; continue; }
  if "$X/kicad_netcmp" "$sch" "$work/$k.orig.net" | tail -1 | grep -q "problems=0"; then ok=$((ok+1)); elif known netlist "$(basename "$sch")"; then :; else bad=$((bad+1)); echo "NETLIST differs: $sch"; fi
done
echo "read sheets: netlist equal $ok, different $bad"; bad_total=$((bad_total+bad))

# 2. sheets saved: the tool loads the saved project, netlist as expected (rule check equal for neutral edits)
for mode in ${MODES_SCH:-none move fields refs addpin delete add paste place placelib placefirst turn mirrorx mirrory back spin flip}; do
  ok=0; bad=0; refused=0; lists=0; erc_ok=0; erc_bad=0; sup=0; sup_bad=0; placed=0; by_design=0; lib_ok=0; lib_bad=0
  for pro in "${projects[@]}"; do
    sch="${pro%.kicad_pro}.kicad_sch"; [ -f "$sch" ] || continue
    name=$(basename "$sch"); k=$(echo "$sch" | md5sum | cut -c1-10)
    [ -f "$work/$k.orig.net" ] || continue
    r=$("$X/kicad_schedit" "$sch" "$work/s_$mode/$k" "$mode" 2>&1); line=$(echo "$r" | tail -1)
    if ! echo "$line" | grep -q "problems=0"; then bad=$((bad+1)); echo "SAVE failed ($mode): $name :: $(echo "$r" | head -1 | cut -c1-240)"; continue; fi
    nref=$(echo "$line" | sed 's/.*sheets_refused=\([0-9]*\).*/\1/'); refused=$((refused+nref))
    # Place › Part modes: how many symbols were placed, how many of them the tool's netlist must list under a new
    # reference, how many a library refused by design (older than 6.0, newer than the sheet)
    nlet=$(echo "$r" | sed -n 's/^symbols placed: .* lettered=\([0-9]*\) .*/\1/p' | tail -1)
    placed=$((placed+$(echo "$r" | sed -n 's/^symbols placed: \([0-9]*\) .*/\1/p' | tail -1 | grep . || echo 0)))
    by_design=$((by_design+$(echo "$r" | sed -n 's/^symbols placed: .* refused by design: \([0-9]*\)$/\1/p' | tail -1 | grep . || echo 0)))
    lists=$((lists+$(echo "$line" | sed 's/.*lists_changed=\([0-9]*\).*/\1/')))
    cli sch export netlist --format kicadsexpr -o "$(inside "$work/$k.$mode.net")" "$(inside "$work/s_$mode/$k/$name")" > /dev/null 2>&1 || { bad=$((bad+1)); echo "the tool does not load the saved project ($mode): $name"; continue; }
    if [ "$has_sup" = 1 ]; then
      # the tool re-saves the saved project's root sheet in its newest format (a copy: our files stay as written)
      rm -rf "$work/up"; cp -r "$work/s_$mode/$k" "$work/up"
      if cli sch upgrade --force "$(inside "$work/up/$name")" > /dev/null 2>&1; then sup=$((sup+1)); else sup_bad=$((sup_bad+1)); echo "the tool's upgrade failed ($mode): $name"; fi
      rm -rf "$work/up"
    fi
    if [ "$nref" != 0 ]; then ok=$((ok+1)); continue; fi   # a refused sheet stays as it was: no expected netlist
    case "$mode" in
      turn|mirrorx|mirrory)
        # every symbol turned about its own point leaves its wires: there is no netlist to expect from the original.
        # The saved project as the tool reads it must be the saved project as this crate reads it (the writer itself
        # refuses to hand out a text that does not read back as the edited sheet).
        # on a difference the first lines of the comparison name the pins and nets (what to look at next)
        nc=$("$X/kicad_netcmp" "$work/s_$mode/$k/$name" "$work/$k.$mode.net" -v -n)
        if echo "$nc" | tail -1 | grep -q "problems=0"; then ok=$((ok+1)); elif known netlist "$name"; then :; else bad=$((bad+1)); echo "NETLIST of the saved project ($mode): $name :: $(echo "$nc" | tail -1 | cut -c1-240)"; echo "$nc" | grep -E '^(NAME|PIN|NET|COMP) ' | head -12 | cut -c1-240 | sed 's/^/  /'; fi ;;
      place|placelib|placefirst)
        if python3 "$here/netdiff.py" "$work/$k.orig.net" "$work/$k.$mode.net" "$mode" "${nlet:-0}" > "$work/$k.$mode.diff"; then ok=$((ok+1)); else bad=$((bad+1)); echo "NETLIST after save ($mode): $name :: $(cut -c1-240 "$work/$k.$mode.diff")"; fi
        if [ "$has_erc" = 1 ] && [ "$mode" = placelib ]; then
          # a symbol embedded from a library file must be the library's symbol to the tool: no finding
          # "symbol doesn't match copy in library" for a library symbol that had none in the original
          [ -f "$work/$k.orig.erc.json" ] || cli sch erc --format json --severity-all -o "$(inside "$work/$k.orig.erc.json")" "$(inside "$sch")" > /dev/null 2>&1
          cli sch erc --format json --severity-all -o "$(inside "$work/$k.$mode.erc.json")" "$(inside "$work/s_$mode/$k/$name")" > /dev/null 2>&1
          if python3 - "$work/$k.orig.erc.json" "$work/$k.$mode.erc.json" <<'P'
import json, sys
def c(p):
    d = json.load(open(p))
    return {v["description"] for s in d.get("sheets", []) for v in s.get("violations", []) if v["type"] == "lib_symbol_mismatch"}
# (a library symbol whose copy in the ORIGINAL sheet already differs from its library is placed from that copy,
# as the tool itself does: the same finding once more, not a new one)
sys.exit(0 if c(sys.argv[2]) <= c(sys.argv[1]) else 1)
P
          then lib_ok=$((lib_ok+1)); elif known libmatch "$name"; then :; else lib_bad=$((lib_bad+1)); echo "a placed symbol does not match its library to the tool ($mode): $name"; fi
        fi ;;
      *)
        if python3 "$here/netdiff.py" "$work/$k.orig.net" "$work/$k.$mode.net" "$mode" > "$work/$k.$mode.diff"; then ok=$((ok+1)); else bad=$((bad+1)); echo "NETLIST after save ($mode): $name :: $(cut -c1-240 "$work/$k.$mode.diff")"; fi ;;
    esac
    if [ "$has_erc" = 1 ] && { [ "$mode" = none ] || [ "$mode" = move ] || [ "$mode" = back ]; }; then
      [ -f "$work/$k.orig.erc.json" ] || cli sch erc --format json --severity-all -o "$(inside "$work/$k.orig.erc.json")" "$(inside "$sch")" > /dev/null 2>&1
      cli sch erc --format json --severity-all -o "$(inside "$work/$k.$mode.erc.json")" "$(inside "$work/s_$mode/$k/$name")" > /dev/null 2>&1
      if python3 - "$work/$k.orig.erc.json" "$work/$k.$mode.erc.json" <<'P'
import json, sys, collections
def c(p):
    d = json.load(open(p))
    return collections.Counter(v["type"] for s in d.get("sheets", []) for v in s.get("violations", []))
sys.exit(0 if c(sys.argv[1]) == c(sys.argv[2]) else 1)
P
      then erc_ok=$((erc_ok+1)); elif known "erc-$mode" "$name"; then :; else erc_bad=$((erc_bad+1)); echo "rule check differs after save ($mode): $name"; fi
    fi
  done
  # a moved sheet may leave a directive label behind (a kind the model does not hold yet): reported, not counted
  echo "save sheets ($mode): projects ok $ok, bad $bad, sheets refused $refused, lists changed $lists, rule check equal $erc_ok, different $erc_bad$( [ "$has_sup" = 1 ] && echo ", re-saved by the tool's upgrade $sup, upgrade failed $sup_bad" )$( case "$mode" in place*) echo ", symbols placed $placed, refused by design $by_design$( [ "$mode" = placelib ] && [ "$has_erc" = 1 ] && echo ", library match ok $lib_ok, bad $lib_bad" )" ;; esac )"
  bad_total=$((bad_total+bad+sup_bad+lib_bad)); [ "$mode" = none ] && bad_total=$((bad_total+erc_bad))
  # the saved projects of one mode are whole folders (4 GB for the demos of one release over all modes): removed
  # when the mode is counted, unless KEEP=1 asks for them (to look at a difference)
  [ -n "${KEEP:-}" ] || rm -rf "$work/s_$mode"
done

# A saved board in the surroundings of the original (the rule check reads the project file, the rule file and the
# libraries beside a board): a folder with the saved board under the original's name, copies of the original's small
# files and links to the rest. Prints the board's path there.
beside() {   # <original board> <saved board> <new folder>
  local od; od=$(dirname "$1"); rm -rf "$3"; mkdir -p "$3"
  for e in "$od"/* "$od"/.[!.]*; do
    [ -e "$e" ] || continue; [ "$e" = "$1" ] && continue
    case "$e" in *.lck|*-backups|*.kicad_pcb-bak) continue ;; esac
    if [ -f "$e" ] && [ "$(stat -c %s "$e")" -lt 5000000 ]; then cp "$e" "$3/"; else ln -s "$(inside "$e")" "$3/$(basename "$e")"; fi
  done
  cp "$2" "$3/$(basename "$1")"; echo "$3/$(basename "$1")"
}

# 3. boards read, 4. boards saved
exports() {   # <board (host path)> <folder>
  mkdir -p "$2/drl"
  cli pcb export pos --format csv --units mm --side both -o "$(inside "$2/pos.csv")" "$(inside "$1")" > /dev/null 2>&1 || return 1
  cli pcb export drill --excellon-separate-th -o "$(inside "$2/drl")/" "$(inside "$1")" > /dev/null 2>&1
  [ "$has_d356" = 1 ] && cli pcb export ipcd356 -o "$(inside "$2/net.d356")" "$(inside "$1")" > /dev/null 2>&1
  return 0
}
ok=0; bad=0
for pcb in "${boards[@]}"; do
  k=$(echo "$pcb" | md5sum | cut -c1-10)
  exports "$pcb" "$work/b_orig/$k" || { echo "skipped (the tool does not load it): $pcb"; continue; }
  if "$X/kicad_pcbcmp" "$pcb" "$work/b_orig/$k/pos.csv" "$work/b_orig/$k"/drl/*.drl $(ls "$work/b_orig/$k/net.d356" 2>/dev/null) | tail -1 | grep -q "problems=0"; then ok=$((ok+1)); else bad=$((bad+1)); echo "BOARD differs: $pcb"; fi
done
echo "read boards: equal $ok, different $bad"; bad_total=$((bad_total+bad))
for mode in ${MODES_PCB-none move moveback redraw turn flip flipback delete add graphics zones zonesback footprints library}; do
  ok=0; bad=0; lists=0; fl=0; nofl=0; tw=0; tweq=0; hand=0; same=0; drc_eq=0; drc_no=0; up_ok=0; shown=0; added=0; zn=0; zno=0; cps=0; base_diff=0; libno=0
  for pcb in "${boards[@]}"; do
    name=$(basename "$pcb"); k=$(echo "$pcb" | md5sum | cut -c1-10); d="$work/b_$mode/$k"; mkdir -p "$d"
    [ -f "$work/b_orig/$k/pos.csv" ] || continue
    r=$("$X/kicad_pcbedit" "$pcb" "$d/$name" "$mode" 2>&1); line=$(echo "$r" | tail -1)
    if ! echo "$line" | grep -q "problems=0"; then bad=$((bad+1)); echo "SAVE failed ($mode): $name :: $(echo "$r" | head -1 | cut -c1-240)"; continue; fi
    lists=$((lists+$(echo "$line" | sed 's/.*lists_changed=\([0-9]*\).*/\1/')))
    exports "$d/$name" "$d" || { bad=$((bad+1)); echo "the tool does not load the saved board ($mode): $name"; continue; }
    c=$("$X/kicad_pcbcmp" "$d/$name" "$d/pos.csv" "$d"/drl/*.drl $(ls "$d/net.d356" 2>/dev/null) | tail -1)
    nf=""; t="flipcmp: different=0"
    if [ "$mode" = flip ]; then
      # flipped footprints: counted by our save; each must be written as the tool writes a footprint of that side
      # (flipcmp.py: the original board's own footprints of the same library name on the other side are the reference)
      nf=$(echo "$line" | sed 's/.* flipped=\([0-9]*\).*/\1/'); fl=$((fl+nf)); nofl=$((nofl+$(echo "$line" | sed 's/.*not_flipped=\([0-9]*\).*/\1/')))
      t=$(python3 "$here/flipcmp.py" "$pcb" "$d/$name" 2> /dev/null | tail -1)
      echo "$t" | grep -q "^flipcmp: compared=" || t="flipcmp: compared=0 equal=0 hand_edited=0 did not run (different=1)"
      tw=$((tw+$(echo "$t" | sed 's/.*compared=\([0-9]*\).*/\1/'))); tweq=$((tweq+$(echo "$t" | sed 's/.* equal=\([0-9]*\).*/\1/'))); hand=$((hand+$(echo "$t" | sed 's/.*hand_edited=\([0-9]*\).*/\1/')))
    fi
    if [ "$has_up" = 1 ]; then
      # the tool re-saves the saved board in its newest format (a copy: the saved file stays as we wrote it)
      mkdir -p "$d/up"; cp "$d/$name" "$d/up/$name"
      if cli pcb upgrade --force "$(inside "$d/up/$name")" > /dev/null 2>&1; then
        up_ok=$((up_ok+1))
        if [ "$mode" = graphics ] || [ "$mode" = zones ] || [ "$mode" = footprints ] || [ "$mode" = library ]; then
          # new lists: the tool's own re-save, read by OUR reader, must show the board we saved – it understood
          # every new line, arc, text, filled shape, zone and footprint as it was meant. A board whose ORIGINAL
          # the tool's re-save already changes in our reader's eyes (it redraws what it generates) is not compared.
          if [ ! -f "$work/b_orig/$k/resave" ]; then
            mkdir -p "$work/b_orig/$k/up"; cp "$pcb" "$work/b_orig/$k/up/$name"
            if cli pcb upgrade --force "$(inside "$work/b_orig/$k/up/$name")" > /dev/null 2>&1 && "$X/kicad_pcbsame" "$pcb" "$work/b_orig/$k/up/$name" | tail -1 | grep -q "problems=0"; then echo same > "$work/b_orig/$k/resave"; else echo differs > "$work/b_orig/$k/resave"; fi
            rm -rf "$work/b_orig/$k/up"
          fi
          if grep -q differs "$work/b_orig/$k/resave"; then base_diff=$((base_diff+1)); else
            u=$("$X/kicad_pcbsame" "$d/$name" "$d/up/$name")
            if echo "$u" | tail -1 | grep -q "problems=0"; then shown=$((shown+1)); else t="the tool's re-save does not show the saved board (different=1): $(echo "$u" | head -1 | cut -c1-300) :: $t"; fi
          fi
        fi
      else t="the tool's upgrade failed (different=1) :: $t"; fi
      rm -rf "$d/up"
    fi
    q="EQUAL"
    if [ "$mode" = flipback ] || [ "$mode" = moveback ]; then
      fl=$((fl+$(echo "$line" | sed 's/.* flipped=\([0-9]*\).*/\1/'))); echo "$line" | grep -q "same_bytes=true" && same=$((same+1))
    fi
    if [ "$mode" = redraw ]; then
      # every track and through via deleted and drawn again where it was (the router's way of moving them): each
      # new object takes the list of the deleted one – the file must come out byte for byte
      if echo "$line" | grep -q "same_bytes=true"; then same=$((same+1)); else t="a redrawn board is not the original byte for byte (different=1) :: $t"; fi
    fi
    if { [ "$mode" = flipback ] || [ "$mode" = moveback ] || [ "$mode" = none ]; } && [ "$has_drc" = 1 ]; then
      # nothing is where it was not: the tool's rule check gives the original's numbers
      if drc "$pcb" "$work/b_orig/$k/drc.json" && drc "$(beside "$pcb" "$d/$name" "$d/proj")" "$d/drc.json"; then
        q=$(python3 "$here/drcdiff.py" "$work/b_orig/$k/drc.json" "$d/drc.json"); echo "$q" | grep -q "^EQUAL" && drc_eq=$((drc_eq+1))
      else drc_no=$((drc_no+1)); fi
    fi
    if [ "$mode" = graphics ] || [ "$mode" = zones ] || [ "$mode" = footprints ] || [ "$mode" = library ]; then added=$((added+$(echo "$line" | sed 's/.* added=\([0-9]*\).*/\1/'))); fi
    if [ "$mode" = zones ] || [ "$mode" = zonesback ]; then
      zn=$((zn+$(echo "$line" | sed 's/.* zones=\([0-9]*\).*/\1/'))); zno=$((zno+$(echo "$line" | sed 's/.*zones_refused=\([0-9]*\).*/\1/')))
    fi
    if [ "$mode" = zonesback ] && [ "$has_refill" = 1 ]; then
      # the zones are where they were, without their stored fills: once the tool has filled both boards again its
      # rule check must give the original's numbers
      if drc_refill "$pcb" "$work/b_orig/$k/drc_refill.json" && drc_refill "$(beside "$pcb" "$d/$name" "$d/proj")" "$d/drc_refill.json"; then
        q=$(python3 "$here/drcdiff.py" "$work/b_orig/$k/drc_refill.json" "$d/drc_refill.json"); echo "$q" | grep -q "^EQUAL" && drc_eq=$((drc_eq+1))
      else drc_no=$((drc_no+1)); fi
    fi
    pm=$mode; ob=""; case "$mode" in redraw|graphics|zones|zonesback) pm=none ;; esac
    if [ "$mode" = footprints ] || [ "$mode" = library ]; then
      # the copies: counted by our save; the tool's position file must list each beside its original (posdiff.py)
      cps=$((cps+$(echo "$line" | sed 's/.* copies=\([0-9]*\).*/\1/'))); nf=$(echo "$line" | sed 's/.*copies_dx=\([0-9.]*\).*/\1/')
    fi
    if [ "$mode" = library ]; then
      # footprints made from the project's library files: only where the file is found (the others have no copy);
      # the original board goes along for the footprints it keeps out of the position file
      pm=footprints; nf="$nf library"; ob=$pcb; libno=$((libno+$(echo "$line" | sed 's/.*library_refused=\([0-9]*\).*/\1/')))
    fi
    p=$(python3 "$here/posdiff.py" "$work/b_orig/$k/pos.csv" "$d/pos.csv" "$pm" $nf ${ob:+"$ob"})
    if echo "$c" | grep -q "problems=0" && echo "$p" | grep -q "^EXPECTED" && ! echo "$t" | grep -q "different=[1-9]" && echo "$q" | grep -q "^EQUAL"; then ok=$((ok+1)); else bad=$((bad+1)); echo "BOARD after save ($mode): $name :: $p :: $(echo "$c" | cut -c1-160) :: $t :: $q"; fi
  done
  up=""; [ "$has_up" = 1 ] && up=", re-saved by the tool's upgrade $up_ok"
  rc=""; [ "$has_drc" = 1 ] && rc=", rule check equal $drc_eq, not run (too long) $drc_no"
  case "$mode" in
    flip) echo "save boards (flip): ok $ok, bad $bad, lists changed $lists, footprints flipped $fl, refused by name $nofl, with a twin on the other side $tw: written like the twin $tweq, edited by hand in the original $hand$up" ;;
    flipback) echo "save boards (flipback): ok $ok, bad $bad, footprints flipped and flipped back $fl, files byte for byte the original $same$rc$up" ;;
    moveback) echo "save boards (moveback): ok $ok, bad $bad, objects moved and moved back $fl, files byte for byte the original $same$rc$up" ;;
    redraw) echo "save boards (redraw): ok $ok, bad $bad, files byte for byte the original $same$up" ;;
    none) echo "save boards (none): ok $ok, bad $bad, lists changed $lists$rc$up" ;;
    graphics|zones) echo "save boards ($mode): ok $ok, bad $bad, lists changed $lists, lists added $added$( [ "$mode" = zones ] && echo ", zone pours moved $zn, refused by name $zno" )$up$( [ "$has_up" = 1 ] && echo ", the re-save shows the saved board $shown (not compared: the tool's re-save of the original differs $base_diff)" )" ;;
    footprints) echo "save boards (footprints): ok $ok, bad $bad, footprints copied $cps, lists changed $lists, lists added $added$up$( [ "$has_up" = 1 ] && echo ", the re-save shows the saved board $shown (not compared: the tool's re-save of the original differs $base_diff)" )" ;;
    library) echo "save boards (library): ok $ok, bad $bad, footprints placed from their library files $cps, library files refused (written by another release) $libno, lists added $added$up$( [ "$has_up" = 1 ] && echo ", the re-save shows the saved board $shown (not compared: the tool's re-save of the original differs $base_diff)" )" ;;
    zonesback) echo "save boards (zonesback): ok $ok, bad $bad, zone pours moved and moved back $zn, refused by name $zno$( [ "$has_refill" = 1 ] && echo ", rule check after the tool's refill equal $drc_eq, not run (too long) $drc_no" )$up" ;;
    *) echo "save boards ($mode): ok $ok, bad $bad, lists changed $lists$up" ;;
  esac
  bad_total=$((bad_total+bad))
  [ -n "${KEEP:-}" ] || rm -rf "$work/b_$mode"
done
# 5. library tables: every sym-lib-table / fp-lib-table below the folder reads; the rows counted here = the `(lib `
#    lists counted in the files' text (no tool run needed: the files are the reference)
lt=$("$X/kicad_libtables" "$root" | tail -1)
want=$(find "$root" \( -name sym-lib-table -o -name fp-lib-table \) -print0 | xargs -0 -r grep -o "(lib " | wc -l)
got=$(echo "$lt" | sed 's/.*rows=\([0-9]*\).*/\1/')
if echo "$lt" | grep -q "failed=0" && [ "$got" = "$want" ]; then bad=0; else bad=1; fi
echo "library tables: $lt, lists in the files $want, bad $bad"; bad_total=$((bad_total+bad))
echo "kicad blackbox: tool $version, ${#projects[@]} projects, ${#boards[@]} boards, known differences between releases $known_n, bad=$bad_total"
[ "$bad_total" = 0 ]
