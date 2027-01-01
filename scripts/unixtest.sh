#!/bin/zsh
# End-to-end test of the gbackup CLI on macOS and Linux (needs zsh, python3, perl, nc). Uses only a temp folder; no keychain.
cd "${0:A:h}/.."
G=${GBACKUP_BIN:-$PWD/target/release/gbackup}   # GBACKUP_BIN tests another build, e.g. a cross-compiled one
G=${G:A} # some tests change folder
T=$(mktemp -d); export GBACKUP_HOME=$T/home GBACKUP_PASSWORD=test-pass-123 GBACKUP_NO_KEYCHAIN=1
export GBACKUP_REPORT_URL=http://127.0.0.1:8794/api/error   # problem reports made by this test never leave this computer
fail=0
check() { if eval "$2"; then echo "PASS  $1"; else echo "FAIL  $1"; fail=$((fail+1)); fi }
j() { python3 -c "import sys,json; d=json.load(sys.stdin); print($1)"; }
mkdir -p $T/src/sub $T/src/node_modules
for i in 1 2 3 4 5; do head -c 3000000 /dev/urandom > $T/src/f$i.bin; done
echo hello > $T/src/sub/note.txt; echo junk > $T/src/node_modules/x.js
SRC=$(cd $T/src && pwd -P)

$G plan add docs -s $T/src --to $T/repo --fast-restore $T/fast >/dev/null; check 'plan add' '[ $? = 0 ]'
$G -q backup docs >/dev/null; check 'first backup' '[ $? = 0 ]'
echo changed >> $T/src/sub/note.txt
$G -q backup docs >/dev/null; check 'second backup' '[ $? = 0 ]'
check 'two restore points' '[ "$($G -q --json snapshots docs | j "len(d[\"snapshots\"])")" = 2 ]'
check 'fast restore flagged' '[ "$($G -q --json snapshots docs | j "d[\"snapshots\"][1][\"fast_restore\"]")" = True ]'
$G -q restore docs --to $T/out >/dev/null; check 'restore' '[ $? = 0 ]'
check 'restored files identical' 'diff -r -x node_modules $T/src $T/out >/dev/null'
check 'build files skipped' '[ ! -e $T/out/node_modules ]'
$G -q check docs --full >/dev/null; check 'verify every byte' '[ $? = 0 ]'

check 'browse lists the top folder' '$G -q ls docs | grep -q "sub/" && $G -q ls docs | grep -q f1.bin'
check 'browse into a folder' '$G -q ls docs "latest:$SRC/sub" | grep -q note.txt'
check 'find by name' '[ "$($G -q --json find docs NOTE | j "len(d[\"matches\"])")" = 1 ]'
check 'two versions of the changed file' '[ "$($G -q --json versions docs $SRC/sub/note.txt | j "len(d[\"versions\"])")" = 2 ]'
OLD=$($G -q --json versions docs $SRC/sub/note.txt | j 'd["versions"][1]["snapshot"]')
$G -q restore docs "$OLD:$SRC/sub/note.txt" --to $T/oldver >/dev/null
check 'restore the older version' '[ "$(cat $T/oldver/note.txt)" = hello ]'

check 'a fast copy is not put where a backup is kept' '! $G -q fast-restore enable docs $T/repo >/dev/null 2>&1 && [ -f $T/repo/config ]'
(cd $T && $G -q plan add rel -s $T/src --to relrepo >/dev/null)
check 'a destination is kept by its full path' '[ -f $T/relrepo/config ] && $G plan show rel | grep -q "destination: *.*/relrepo"'
$G -q backup rel >/dev/null; rm "$(find $T/relrepo/data -type f -size +1k | xargs ls -S | head -1)"
check 'a missing piece is found' '! $G -q check rel >/dev/null 2>&1'
health() { $G -q --json status | j "[p['health'] for p in d['plans'] if p['plan']['name'] == '$1'][0]"; }
check 'status says so, not "protected"' '[ "$(health rel)" = damaged ] && $G status | grep -q "^rel.*PROBLEM"'
$G -q backup rel >/dev/null
check 'and sent again by the next backup' '$G -q check rel --full >/dev/null && $G -q restore rel --to $T/relout >/dev/null && diff -r -x node_modules $T/src $T/relout >/dev/null'
$G -q plan remove rel >/dev/null

mv $T/repo $T/repo.gone
check 'offline restore from fast copy' '[ "$($G -q --json restore docs --to $T/out2 | j "d[\"restore\"][\"source\"]")" = fast_restore ] && diff -r -x node_modules $T/src $T/out2 >/dev/null'
mv $T/repo.gone $T/repo

mkdir -p $T/big; for i in $(seq 1 12); do head -c 50000000 /dev/urandom > $T/big/b$i.bin; done
$G plan add big -s $T/big --to $T/bigrepo >/dev/null
$G -q backup big >/dev/null 2>&1 & PID=$!
for i in $(seq 1 600); do S=$(du -sm $T/bigrepo | cut -f1); [ "$S" -ge 250 ] && break; perl -e 'select(undef,undef,undef,0.05)'; done
kill -9 $PID 2>/dev/null; wait $PID 2>/dev/null; echo "      killed at ${S} MB"
ADDED=$($G -q --json backup big | j 'd["backups"][0]["destination"]["bytes_added"]'); echo "      rerun sent $((ADDED/1000000)) MB of 600"
check 'resume sent only the missing part' '[ $ADDED -lt 450000000 ] && [ $ADDED -gt 0 ]'
$G -q restore big --to $T/bigout >/dev/null; check 'resumed backup restores identical' 'diff -r $T/big $T/bigout >/dev/null'
$G -q check big --full >/dev/null; check 'resumed backup verifies' '[ $? = 0 ]'
rm -rf $T/big $T/bigrepo $T/bigout   # 1.8 GB: a small temp disk (Linux keeps /tmp in memory) needs the room for what follows

# Filters: ready-made ones and the user's own.
# Each system keeps its apps and caches in its own places, and the filters know them.
if [ "$(uname)" = Darwin ]; then APPDIR=Applications/Tool.app; APPFILE=$APPDIR/Contents/bin; CACHEDIR=Library/Caches
else APPDIR=.local/share/flatpak; APPFILE=$APPDIR/app/tool/bin; CACHEDIR=.cache; fi
mkdir -p $T/fsrc/${APPFILE:h} $T/fsrc/$CACHEDIR/x $T/fsrc/Work "$T/fsrc/Old Stuff"
echo app > $T/fsrc/$APPFILE; echo c > $T/fsrc/$CACHEDIR/x/blob; echo junk > $T/fsrc/.DS_Store
echo lock > "$T/fsrc/Work/~\$report.docx"; echo part > $T/fsrc/Work/movie.crdownload; echo real > $T/fsrc/Work/report.docx
echo art > $T/fsrc/Work/poster.psd; echo old > "$T/fsrc/Old Stuff/a.txt"; echo vid > $T/fsrc/Work/clip.mp4
$G plan add filt -s $T/fsrc --to $T/frepo --exclude '*.psd' --exclude 'Old Stuff' >/dev/null
$G -q backup filt >/dev/null; $G -q restore filt --to $T/fout >/dev/null
check 'real work is kept' '[ "$(cat $T/fout/Work/report.docx)" = real ] && [ -e $T/fout/Work/clip.mp4 ]'
check 'installed software is left out' '[ ! -e $T/fout/$APPDIR ]'
check 'system clutter and caches are left out' '[ ! -e $T/fout/.DS_Store ] && [ ! -e $T/fout/$CACHEDIR ]'
check 'lock files and unfinished downloads are left out' '[ ! -e "$T/fout/Work/~\$report.docx" ] && [ ! -e $T/fout/Work/movie.crdownload ]'
check 'own patterns are left out' '[ ! -e $T/fout/Work/poster.psd ] && [ ! -e "$T/fout/Old Stuff" ]'
$G -q plan filter filt --on videos --off apps --unskip '*.psd' >/dev/null
$G -q backup filt >/dev/null; $G -q restore filt --to $T/fout2 >/dev/null
check 'switching filters changes the next backup' '[ ! -e $T/fout2/Work/clip.mp4 ] && [ -e $T/fout2/$APPFILE ] && [ -e $T/fout2/Work/poster.psd ]'
$G plan add nofilt -s $T/fsrc --to $T/frepo2 --no-filters --keep-build-files >/dev/null
$G -q backup nofilt >/dev/null; $G -q restore nofilt --to $T/fout3 >/dev/null
check 'no filters keeps everything' 'diff -r $T/fsrc $T/fout3 >/dev/null'
check 'the log records what happened' '$G logs -n 400 | grep -q "\[filt\] backup to .* finished" && $G logs -n 400 | grep -q "\[docs\] restore of"'
check 'the log never holds the password' '! grep -rq "test-pass-123" $GBACKUP_HOME/logs'
# Files only their own program may read: left out by name, never counted as skipped.
# Other unreadable files are counted, and named in the log only a few times.
if [ "$(uname)" = Darwin ]; then CP="Library/Application Support/Google/Chrome/Crashpad"; TB="Library/Application Support/FileProvider/2CDD41F6/wharf/tombstone"
else CP=".config/google-chrome/Crashpad"; TB=; fi
mkdir -p "$T/lsrc/$CP" "$T/lsrc/locked"; echo s > "$T/lsrc/$CP/settings.dat"; echo k > $T/lsrc/keep.txt
[ -n "$TB" ] && mkdir -p "$T/lsrc/$TB" && echo a > "$T/lsrc/$TB/a"
for n in $(seq 30); do echo x > $T/lsrc/locked/f$n; done
chmod 000 "$T/lsrc/$CP/settings.dat" $T/lsrc/locked/f*; [ -n "$TB" ] && chmod 000 "$T/lsrc/$TB/a"
$G plan add locked -s $T/lsrc --to $T/lrepo >/dev/null; $G -q backup locked >/dev/null 2>&1
check 'locked crash reports and tombstones are left out, other locked files counted' '[ "$($G -q --json status | j "[p[\"state\"][\"last_unreadable\"] for p in d[\"plans\"] if p[\"plan\"][\"name\"]==\"locked\"][0]")" = 30 ]'
check 'unreadable files are named in the log a few times only' '[ $($G logs -n 2000 | grep -c "\[locked\] warning: .*locked/f") -le 20 ] && $G logs -n 2000 | grep -q "\[locked\] more could not be read"'
chmod -R u+rwX $T/lsrc

# The assistant interface (MCP).
MCP=$(printf '%s\n' '{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"t","version":"1"}}}' '{"jsonrpc":"2.0","id":2,"method":"tools/list"}' '{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"status","arguments":{}}}' "{\"jsonrpc\":\"2.0\",\"id\":4,\"method\":\"tools/call\",\"params\":{\"name\":\"create_backup\",\"arguments\":{\"name\":\"viamcp\",\"folders\":[\"$T/src\"],\"destination\":\"$T/mcprepo\"}}}" "{\"jsonrpc\":\"2.0\",\"id\":5,\"method\":\"tools/call\",\"params\":{\"name\":\"restore\",\"arguments\":{\"plan\":\"docs\",\"target\":\"$T/src\"}}}" '{"jsonrpc":"2.0","id":6,"method":"tools/call","params":{"name":"logs","arguments":{"lines":500}}}' | $G mcp)
print -r -- "$MCP" > $T/mcp.out
check 'assistant interface lists its tools' 'grep -q "\"create_backup\"" $T/mcp.out && grep -q "\"change_backup\"" $T/mcp.out && grep -q "\"file_versions\"" $T/mcp.out'
mcp_err() { python3 -c "
import sys, json
for line in open(sys.argv[1]):
    if line.strip():
        m = json.loads(line)
        if m.get('id') == int(sys.argv[2]):
            r = m['result']; sys.exit(0 if r['isError'] and sys.argv[3] in r['content'][0]['text'] else 1)
sys.exit(1)" $T/mcp.out "$1" "$2"; }
check 'assistant cannot create a backup it could not give its own password' 'mcp_err 4 "own password" && ! $G plan list | grep -q viamcp'
check 'a refused backup leaves nothing behind at the destination' '[ ! -e $T/mcprepo/config ]'
check 'assistant cannot restore over existing files' 'mcp_err 5 "already has files"'
check 'nothing the assistant is given holds the password' '! grep -q "test-pass-123" $T/mcp.out'
check 'recovery password is never shown into a pipe' '! $G plan recovery docs 2>/dev/null | grep -q "test-pass-123"'

mkdir -p $T/hist; echo one > $T/hist/a.txt
$G plan add hist -s $T/hist --to $T/histrepo --keep all >/dev/null
for d in $(seq 40 -1 1); do GBACKUP_TEST_SNAPSHOT_TIME="$(python3 -c "import datetime; print((datetime.datetime.now(datetime.timezone.utc) - datetime.timedelta(days=$d)).strftime('%Y-%m-%dT12:00:00Z'))")[UTC]" $G -q backup hist >/dev/null 2>&1; done
$G -q backup hist >/dev/null
BEFORE=$($G -q --json snapshots hist | j 'len(d["snapshots"])')
# An assistant may not shorten history or leave out everything: those delete or empty backups.
print -r -- "$(printf '%s\n' '{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"t","version":"1"}}}' '{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"change_backup","arguments":{"plan":"hist","keep":"recent:10d:2w"}}}' '{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"change_backup","arguments":{"plan":"hist","skip":["*"]}}}' 'this is not json' '{"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"status","arguments":{}}}' '{"jsonrpc":"2.0","id":5,"method":"tools/call","params":{"name":"change_backup","arguments":{"plan":"hist","keep":"recent:3650d:520w"}}}' '{"jsonrpc":"2.0","id":6,"method":"tools/call","params":{"name":"change_backup","arguments":{"plan":"hist","skip":["{*}"]}}}' | $G mcp 2>/dev/null)" > $T/mcp2.out
mcp2_err() { python3 -c "
import sys, json
for line in open(sys.argv[1]):
    if line.strip():
        m = json.loads(line)
        if m.get('id') == int(sys.argv[2]):
            r = m['result']; sys.exit(0 if r['isError'] and sys.argv[3] in r['content'][0]['text'] else 1)
sys.exit(1)" $T/mcp2.out "$1" "$2"; }
check 'assistant cannot shorten history' 'mcp2_err 2 "would remove" && [ "$($G -q --json snapshots hist | j "len(d[\"snapshots\"])")" = $BEFORE ] && $G plan show hist | grep -qi "keep everything\|nothing is ever removed\|all"'
check 'nor set a rule that would shorten it later' 'mcp2_err 5 "in time"'
check 'assistant cannot leave out everything' 'mcp2_err 3 "leave out everything" && mcp2_err 6 "leave out everything"'
check 'a malformed message does not end the assistant session' 'grep -q "\"id\":4" $T/mcp2.out && grep -q "32700" $T/mcp2.out'
$G -q plan keep hist recent:10d:2w >/dev/null
KEPT=$($G -q --json cleanup hist --preview | j 'd["cleanup"]["kept"]')
check 'preview removes nothing' '[ "$($G -q --json snapshots hist | j "len(d[\"snapshots\"])")" = $BEFORE ]'
$G -q cleanup hist >/dev/null
AFTER=$($G -q --json snapshots hist | j 'len(d["snapshots"])'); echo "      $BEFORE points in time, $AFTER after clean-up"
check 'clean-up thins history as previewed' '[ $AFTER = $KEPT ] && [ $AFTER -lt $BEFORE ] && [ $AFTER -ge 3 ]'
$G -q check hist --full >/dev/null; check 'backup verifies after clean-up' '[ $? = 0 ]'
$G -q restore hist --to $T/histout >/dev/null; check 'newest restore intact after clean-up' '[ "$(cat $T/histout/a.txt)" = one ]'

# Nothing the person already has is written over, and a backup is never made among other files.
check 'restore refuses a folder that has files' '! $G -q restore docs --to $T/out >/dev/null 2>&1'
check 'restore --overwrite is the deliberate way' '$G -q restore docs --to $T/out --overwrite >/dev/null'
mkdir -p $T/busyfolder; echo mine > $T/busyfolder/keep.txt
check 'a backup is not created among other files' '! $G plan add mixed -s $T/src --to $T/busyfolder >/dev/null 2>&1 && [ -f $T/busyfolder/keep.txt ] && [ ! -e $T/busyfolder/config ]'
( exec 9>$T/home/state/docs.lock; python3 - <<'PY' &
import fcntl, time, os
f = os.fdopen(9, "w"); fcntl.flock(f, fcntl.LOCK_EX); time.sleep(6)
PY
) ; perl -e 'select(undef,undef,undef,0.8)'
check 'a backup already being worked on is not started twice' '! $G -q backup docs >/dev/null 2>$T/busy.err && grep -q "already being worked on" $T/busy.err'
perl -e 'select(undef,undef,undef,6)'
check 'and runs again once the other has finished' '$G -q backup docs >/dev/null'

# Names Windows and its USB sticks cannot use are restored under a similar one, nothing is lost.
mkdir -p "$T/names/12:30/in" "$T/names/a:b"; echo one > "$T/names/12:30/in/what?.txt"; echo two > "$T/names/a:b/end."; echo three > "$T/names/c:d.txt"; echo four > $T/names/c_d.txt; echo five > $T/names/ok.txt
$G -q plan add names -s $T/names --to $T/namesrepo --no-filters >/dev/null; $G -q backup names >/dev/null
for again in '' --overwrite; do GBACKUP_TEST_PLAIN_NAMES=1 $G -q restore names --to $T/namesout ${=again} >/dev/null
check "names a drive cannot use do not stop a restore $again" '[ $? = 0 ] && [ "$(cd $T/namesout && find . -type f | sort | xargs -I{} cat {} | tr "\n" " ")" = "one two three four five " ] && [ -f $T/namesout/12_30/in/what_.txt ] && [ "$(cat $T/namesout/c_d.txt)" = four ]'; done
$G -q restore names --to $T/namessame >/dev/null; check 'and stay as they are where they can' 'diff -r $T/names $T/namessame'

# A rule that names one exact folder or file leaves out only that one.
mkdir -p "$T/exact/keep" "$T/exact/Old Stuff" "$T/exact/sub/Old Stuff"; echo a > $T/exact/keep/a.txt; echo b > "$T/exact/Old Stuff/b.txt"; echo c > "$T/exact/sub/Old Stuff/c.txt"; echo d > $T/exact/keep/private.key
EX=$(cd $T/exact && pwd -P)
$G plan add exact -s $T/exact --to $T/exactrepo >/dev/null
$G -q plan filter exact --skip "$EX/Old Stuff" --skip "$EX/keep/private.key" >/dev/null
$G -q backup exact >/dev/null; $G -q restore exact --to $T/exactout >/dev/null
check 'a rule for one exact folder leaves out only that folder' '[ ! -e "$T/exactout/Old Stuff" ] && [ -f "$T/exactout/sub/Old Stuff/c.txt" ]'
check 'a rule for one exact file leaves out only that file' '[ ! -e $T/exactout/keep/private.key ] && [ -f $T/exactout/keep/a.txt ]'

# Problem reports: nothing before the person agrees, nothing personal in them, and off means off.
cat > $T/sink.py <<'PY'
import http.server, sys
class H(http.server.BaseHTTPRequestHandler):
    def do_POST(self):
        open(sys.argv[1], "ab").write(self.rfile.read(int(self.headers.get("Content-Length", 0))) + b"\n")
        self.send_response(204); self.end_headers()
    def log_message(self, *a): pass
http.server.HTTPServer(("127.0.0.1", 8794), H).serve_forever()
PY
: > $T/got.jsonl; python3 $T/sink.py $T/got.jsonl & SINK=$!; for i in 1 2 3 4 5 6 7 8 9 10; do nc -z 127.0.0.1 8794 2>/dev/null && break; perl -e 'select(undef,undef,undef,0.2)'; done
mkdir -p "$T/My Private Folder"; echo x > "$T/My Private Folder/tax return.pdf"
$G plan add sam-taxes -s "$T/My Private Folder" --to $T/reprepo >/dev/null; $G -q backup sam-taxes >/dev/null
echo garbage > $T/reprepo/config
$G -q snapshots sam-taxes >/dev/null 2>&1
check 'no problem report before the person has agreed' '[ ! -s $T/got.jsonl ] && ! $G reports test >/dev/null 2>&1 && [ ! -s $T/got.jsonl ]'
$G reports on >/dev/null; $G -q snapshots sam-taxes >/dev/null 2>&1; $G -q snapshots sam-taxes >/dev/null 2>&1
check 'a fault is reported once, not on every repeat' '[ "$(grep -c "GBackup: command line" $T/got.jsonl)" = 1 ]'
check 'a report names no file, folder, backup, path or password' '! grep -q "Private\|tax return\|sam-taxes\|test-pass-123\|$T" $T/got.jsonl'
check 'what was sent is in the log' '$G logs | grep -q "problem report sent to the GBackup team"'
N=$(wc -l < $T/got.jsonl); rm -f $T/home/state/last-report
GBACKUP_PASSWORD=not-it $G -q snapshots docs >/dev/null 2>&1
check 'a wrong password is not reported' '[ "$(wc -l < $T/got.jsonl)" = "$N" ]'
$G reports off >/dev/null; rm -f $T/home/state/last-report; $G -q snapshots sam-taxes >/dev/null 2>&1
check 'switched off, nothing is sent' '[ "$(wc -l < $T/got.jsonl)" = "$N" ]'
$G reports on >/dev/null; rm -f $T/home/state/last-report; GBACKUP_NO_REPORTS=1 $G -q snapshots sam-taxes >/dev/null 2>&1
check 'the environment switch stops reports too' '[ "$(wc -l < $T/got.jsonl)" = "$N" ]'
$G reports off >/dev/null; kill $SINK 2>/dev/null

# Start at login: on writes the system's own entry, off takes it away. Skipped where it is already on.
if $G autostart | grep -q "does not start by itself"; then
  $G autostart on >/dev/null; check 'start at login can be turned on' '$G --json autostart | grep -q true'
  $G autostart off >/dev/null; check 'and off again, leaving nothing behind' '$G --json autostart | grep -q false'
fi

# The daily check: the system's own timer, asked for and taken away. Skipped where a real one is in place.
if [ "$(uname)" = Darwin ]; then THERE='launchctl print gui/$(id -u)/io.gworkshop.gbackup.daily >/dev/null 2>&1'
else THERE='systemctl --user is-active -q gbackup-daily.timer'; fi
if ! eval "$THERE" && { [ "$(uname)" = Darwin ] || systemctl --user show-environment >/dev/null 2>&1; }; then
  check 'no daily check before it is asked for' '$G --json daily-check | grep -q false'
  $G plan schedule docs daily@12:00 >/dev/null; $G daily-check on >/dev/null; check 'the daily check can be turned on' 'eval "$THERE" && $G --json daily-check | grep -q true'
  $G daily-check off >/dev/null; check 'and off again, leaving no timer behind' '! eval "$THERE"'
  $G plan schedule docs off >/dev/null
fi

# Recovery drive: a full copy that restores on another computer with nothing else.
mkdir -p $T/usb
$G -q recovery-drive docs $T/usb >/dev/null; check 'make a recovery drive' '[ $? = 0 ] && [ -f "$T/usb/GBackup Recovery/START HERE.html" ] && [ -f "$T/usb/GBackup Recovery/backup/config" ]'
check 'the recovery drive holds no password' '! grep -rq "test-pass-123" "$T/usb/GBackup Recovery/START HERE.html" "$T/usb/GBackup Recovery/backup-details.json"'
POINTS=$($G -q --json snapshots docs | j 'len(d["snapshots"])')
check 'making it again adds nothing twice' '[ "$($G -q --json recovery-drive docs $T/usb | j "d[\"points_added\"]")" = 0 ]'
check 'another computer connects to the drive' 'GBACKUP_HOME=$T/home2 $G -q connect $T/usb >/dev/null && [ "$(GBACKUP_HOME=$T/home2 $G -q --json snapshots docs | j "len(d[\"snapshots\"])")" = $POINTS ]'
GBACKUP_HOME=$T/home2 $G -q restore docs --to $T/fromusb >/dev/null
check 'files restored from the drive are identical' 'diff -r -x node_modules $T/src $T/fromusb >/dev/null'
check 'the drive verifies byte for byte' 'GBACKUP_HOME=$T/home2 $G -q check docs --full >/dev/null'
mkdir -p $T/disk/GBackup && cp -R $T/repo $T/disk/GBackup/docs
check 'a backup is found from its drive' 'GBACKUP_HOME=$T/home4 $G -q connect $T/disk >/dev/null'
cp -R $T/repo $T/disk/GBackup/more
check 'several backups on a drive are named' 'GBACKUP_HOME=$T/home5 $G -q connect $T/disk 2>&1 | grep -q "GBackup/more"'
check 'a wrong password does not connect' '! GBACKUP_HOME=$T/home3 GBACKUP_PASSWORD=not-it $G -q connect $T/usb >/dev/null 2>&1 && ! GBACKUP_HOME=$T/home3 $G plan list 2>/dev/null | grep -q docs'
check 'a folder with no backup is refused' '! GBACKUP_HOME=$T/home3 $G -q connect $T/src >/dev/null 2>&1'

# Renaming: the points in time, the record of past runs and the next backup all follow the new name.
POINTS=$($G -q --json snapshots docs | j 'len(d["snapshots"])')
$G -q plan rename docs papers >/dev/null; check 'rename a backup' '[ $? = 0 ] && $G plan list | grep -q "^papers " && ! $G plan list | grep -q "^docs "'
check 'a renamed backup keeps its points in time' '[ "$($G -q --json snapshots papers | j "len(d[\"snapshots\"])")" = $POINTS ]'
echo renamed > $T/src/after-rename.txt; $G -q backup papers >/dev/null
check 'a renamed backup keeps backing up into the same history' '[ "$($G -q --json snapshots papers | j "len(d[\"snapshots\"])")" = $((POINTS+1)) ]'
check 'a name with spaces is refused' '! $G -q plan rename papers "my papers" >/dev/null 2>&1 && $G plan list | grep -q "^papers "'
check 'a name already in use is refused' '$G -q plan add other --source $T/src --to $T/other-repo >/dev/null 2>&1; ! $G -q plan rename papers other >/dev/null 2>&1 && $G plan list | grep -q "^papers "'
# The destination goes away mid-way and comes back: the backup waits and carries on.
BEFORE=$($G -q --json snapshots papers | j "len(d[\"snapshots\"])"); echo away > $T/src/while-away.txt
mv $T/repo $T/repo-gone; (sleep 8; mv $T/repo-gone $T/repo) &
$G -q backup papers >/dev/null 2>&1; check 'a backup waits for a destination that went away and carries on' '[ $? = 0 ] && [ "$($G -q --json snapshots papers | j "len(d[\"snapshots\"])")" = $((BEFORE+1)) ]'
wait; mv $T/repo $T/repo-gone
GBACKUP_WAIT_SECS=3 $G -q backup papers >/dev/null 2>&1; check 'a destination that stays away is reported as not connected' '[ $? != 0 ] && grep -q "waiting_for_destination.*true" $GBACKUP_HOME/state/papers.json'
mv $T/repo-gone $T/repo; $G -q backup papers >/dev/null 2>&1; check 'and the backup runs again once it is back' '[ $? = 0 ] && ! grep -q "waiting_for_destination.*true" $GBACKUP_HOME/state/papers.json'
# One more folder for a backup that already exists.
mkdir -p $T/extra/in; echo more > $T/extra/m.txt; EXTRA=$(cd $T/extra && pwd -P)
$G -q plan add more -s $T/src --to $T/morerepo >/dev/null; $G -q backup more >/dev/null
$G -q plan folders more --add $T/extra >/dev/null; $G -q backup more >/dev/null
$G -q restore more --to $T/two >/dev/null; check 'a folder added later is in the next backup, beside the first' '[ "$(cat $T/two$EXTRA/m.txt)" = more ] && [ -f $T/two$SRC/sub/note.txt ]'
check 'adding it again, or a folder inside it, changes nothing' '[ "$($G -q --json plan folders more --add $T/extra --add $T/extra/in | j "len(d[\"added\"])")" = 0 ] && [ "$($G -q --json plan folders more | j "len(d[\"folders\"])")" = 2 ]'
$G -q restore more "$($G -q --json snapshots more | j 'd["snapshots"][0]["id"]')" --to $T/one >/dev/null; check 'a point in time from before restores as it was' '[ -f $T/one/sub/note.txt ] && [ ! -e $T/one$EXTRA ]'
mv $T/extra $T/extra-gone
check 'a folder that is gone stops the backup and says what to do' '$G -q backup more 2>&1 | grep -q "take it out of this backup"'
$G -q plan folders more --remove $EXTRA >/dev/null; check 'taken out, the backup goes on' '$G -q backup more >/dev/null'
check 'the last folder cannot be taken out' '! $G -q plan folders more --remove $SRC >/dev/null 2>&1'
$G -q plan remove more >/dev/null

# A file that can never be read does not stop old points in time from being thinned out.
mkdir -p $T/held; echo a > $T/held/a; echo b > $T/held/b; chmod 000 $T/held/b
$G -q plan add held -s $T/held --to $T/heldrepo >/dev/null; $G -q plan keep held smart >/dev/null
# Eight on one day, and one two weeks later: of that day only the last (of each date, wherever the clock stands) is kept.
for t in 05T01 05T02 05T03 05T04 05T05 05T06 05T07 05T08 20T12; do GBACKUP_TEST_SNAPSHOT_TIME="2026-03-$t:00:00[UTC]" $G -q backup held >/dev/null; done
check 'history is thinned although one file is always skipped' '[ "$($G -q --json snapshots held | j "len(d[\"snapshots\"])")" -le 4 ]'
chmod 600 $T/held/b; $G -q plan remove held >/dev/null

# An emptied folder: the backup is kept, never called protected, and nothing older is thinned out.
mkdir -p $T/many; for i in $(seq 30); do echo $i > $T/many/$i.txt; done
$G -q plan add many -s $T/many --to $T/manyrepo --fast-restore $T/manyfast >/dev/null; $G -q backup many >/dev/null
rm $T/many/*; $G -q backup many >/dev/null; check 'a backup of an emptied folder is not called protected' '[ "$(health many)" = far_fewer_files ]'
$G -q backup many >/dev/null; check 'nor the one after it' '[ "$(health many)" = far_fewer_files ]'
for i in $(seq 30); do echo $i > $T/many/$i.txt; done; $G -q backup many >/dev/null; check 'with the files back all is well again' '[ "$(health many)" = protected ]'
# The destination is gone for good: the copy on this computer still lists and restores.
mv $T/manyrepo $T/manyrepo-gone
check 'with the destination gone the local copy lists its points in time' '[ "$($G -q --json snapshots many | j "len(d[\"snapshots\"])")" -ge 3 ]'
$G -q restore many "$($G -q --json snapshots many | j 'd["snapshots"][0]["id"]')" --to $T/manyout >/dev/null 2>&1; check 'and restores from them' '[ $? = 0 ] && [ "$(ls $T/manyout | wc -l | tr -d " ")" = 30 ]'
$G -q plan remove many >/dev/null

# Rules for what is left out: one that cannot be read, or fits everything, is refused.
check 'a rule that cannot be read is refused' '! $G -q plan filter papers --skip "Old [draft" >/dev/null 2>&1 && $G -q backup papers >/dev/null'
check 'a rule that leaves out everything is refused' '! $G -q plan filter papers --skip "{*}" >/dev/null 2>&1'
check 'without filters nothing is left out' '$G -q plan add all -s $T/src --to $T/allrepo --no-filters >/dev/null; $G -q backup all >/dev/null; $G -q restore all --to $T/allout >/dev/null; [ -f $T/allout/node_modules/x.js ]'
$G -q plan remove all >/dev/null
check 'Papers beside papers is refused' '! $G -q plan add Papers -s $T/src --to $T/caserepo >/dev/null 2>&1 && [ ! -e $T/caserepo ]'
check 'a fast copy that is refused leaves nothing at the destination' '! $G -q plan add half -s $T/src --to $T/halfrepo --fast-restore $T/src >/dev/null 2>&1 && [ ! -e $T/halfrepo ]'
check 'a typing mistake is not the answer for damage' '$G backup --nonsense >/dev/null 2>&1; [ $? = 1 ]'
check 'an update check that fails says so' '! GBACKUP_UPDATE_URL=http://127.0.0.1:9/x $G update --check >/dev/null 2>&1'
$G -q --json plan add rest -s $T/src --to "rest:http://sam:sEcret9@127.0.0.1:9/" >/dev/null 2>&1; printf '%s\n' '[[plan]]' 'name = "signin"' "sources = [\"$T/src\"]" 'destination = "rest:http://sam:sEcret9@127.0.0.1:9/"' '[plan.destination_options]' 'secret_access_key = "sEcret9"' > $T/signin.toml
mkdir -p $T/home9; cp $T/signin.toml $T/home9/config.toml
check 'storage sign-ins are not printed' '! { GBACKUP_HOME=$T/home9 $G plan list; GBACKUP_HOME=$T/home9 $G -q --json plan list; GBACKUP_HOME=$T/home9 $G plan show signin; GBACKUP_HOME=$T/home9 $G -q --json plan show signin; } 2>&1 | grep -q sEcret9'

# What is stored goes out of reach in the middle of a restore (a drive unplugged, a laptop that left the network) and comes back.
$G -q plan add away -s $T/src --to $T/awayrepo >/dev/null; $G -q backup away >/dev/null
mv $T/awayrepo/data $T/data-away; (sleep 3; mv $T/data-away $T/awayrepo/data) &
$G -q restore away --to $T/late >/dev/null 2>$T/late.err; check 'a restore waits for a backup that went out of reach and carries on' '[ $? = 0 ] && diff -r -x node_modules $T/src $T/late >/dev/null'
wait; mv $T/awayrepo/data $T/data-away
$G -q restore away --to $T/never >/dev/null 2>$T/never.err; check 'one that cannot finish says in plain words that the files are not complete' '[ $? != 0 ] && grep -q "are not complete" $T/never.err && ! grep -q "unwrap\|panicked" $T/never.err'
mv $T/data-away $T/awayrepo/data; $G -q plan remove away >/dev/null
$G -q plan share papers --add smb://100.79.0.1/Backups --add smb://u@192.168.0.2/Backups >/dev/null
check 'a share can have several addresses, the home network first' '[ "$($G -q --json plan share papers | j "d[\"addresses\"][0]")" = smb://u@192.168.0.2/Backups ] && [ "$($G -q --json plan share papers | j "len(d[\"addresses\"])")" = 2 ]'
check 'a wrong address is refused' '! $G -q plan share papers --add nonsense >/dev/null 2>&1'
$G -q plan share papers --remove smb://192.168.0.2/backups >/dev/null; check 'an address can be forgotten' '[ "$($G -q --json plan share papers | j "len(d[\"addresses\"])")" = 1 ]'
# Drives that cannot do what the computer's own disk can (macOS can make them without asking for a password).
if [ "$(uname)" = Darwin ]; then
  disk() { mkdir -p $T/$1; hdiutil create -quiet -size $2 -fs "$3" -volname GBT$1 $T/$1.dmg && hdiutil attach -quiet -nobrowse -mountpoint $T/$1 $T/$1.dmg; }
  disk exfat 60m ExFAT; disk small 12m APFS; disk cased 30m 'Case-sensitive APFS'
  mkdir $T/odd; echo hello > $T/odd/a.txt; ln $T/odd/a.txt $T/odd/b.txt; ln -s a.txt $T/odd/link; echo UPPER > $T/cased/Name.txt; echo lower > $T/cased/name.txt
  $G plan add odd -s $T/odd --to $T/oddrepo >/dev/null; $G -q backup odd >/dev/null; $G -q restore odd --to $T/exfat/out >/dev/null 2>&1
  check 'hard-linked files are restored to a drive without hard links' '[ $? = 0 ] && [ "$(cat $T/exfat/out/a.txt $T/exfat/out/b.txt)" = "hello
hello" ]'
  $G plan add cased -s $T/cased --to $T/casedrepo >/dev/null; $G -q backup cased >/dev/null; $G -q restore cased --to $T/uncased >/dev/null 2>&1
  check 'files that differ only in capital letters are both restored' '[ "$(cat $T/uncased/*ame*.txt | sort | tr -d "\n")" = UPPERlower ] || [ "$(cat $T/uncased/*ame*.txt | sort | tr -d "\n")" = lowerUPPER ]'
  $G -q --json restore papers --to $T/small/out > $T/full.json 2>/dev/null; check 'a restore that does not fit says so' '[ $? = 1 ] && grep -q "not enough free space" $T/full.json'
  for d in exfat small cased; do hdiutil detach -quiet -force $T/$d; done
fi
mkdir $T/odd9; echo one > $T/odd9/one.txt; lost=0
for i in 1 2 3 4 5 6 7 8; do (
  export GBACKUP_HOME=$T/three$i; $G -q plan add due -s $T/odd9 --to $T/tr$i/due --schedule hourly; $G -q plan add old -s $T/odd9 --to $T/tr$i/old
  $G -q plan add new -s $T/odd9 --to $T/tr$i/new & $G -q run-due &
  print -r -- '{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"change_backup","arguments":{"plan":"old","schedule":"every:6h"}}}' | $G mcp & wait
) >/dev/null 2>&1; [ "$(GBACKUP_HOME=$T/three$i $G -q --json status | python3 -c 'import sys,json
p={x["plan"]["name"] if isinstance(x.get("plan"),dict) else x.get("plan",x.get("name")): x for x in json.load(sys.stdin)["plans"]}
print(sorted(p), "hours\": 6" in json.dumps(p["old"]), "last_snapshot\": \"" in json.dumps(p["due"]))')" = "['due', 'new', 'old'] True True" ] || lost=$((lost+1)); done
check 'three programs at once: no backup, schedule or record is lost' '[ $lost = 0 ]'
: > $T/three1/config.toml
check 'a damaged list of backups is said, and never written over' '! GBACKUP_HOME=$T/three1 $G -q plan list >/dev/null 2>&1 && ! GBACKUP_HOME=$T/three1 $G -q plan add x -s $T/odd9 --to $T/tr1/x >/dev/null 2>&1 && [ ! -s $T/three1/config.toml ]'
# From the review of Dec 30, 2026.
R9=$T/rev; mkdir -p $R9/a $R9/b $R9/out $R9/far/photos; NOW=$(date +%s)
state() { python3 -c "import json,sys; f='$GBACKUP_HOME/state/$1.json'; d=json.load(open(f)); d.update($2); json.dump(d,open(f,'w'))"; }
health9() { $G -q --json status | j "[p['health'] for p in d['plans'] if p['plan']['name']=='$1'][0]"; }
points9() { $G -q --json snapshots $1 | j "len(d['snapshots'])"; }
# Restoring over a folder never reaches out of it.
mkdir $R9/o $R9/o/photos; echo old > $R9/o/photos/p; echo old > $R9/o/f; ln -s f $R9/o/link; echo 1 > $R9/o/ro; chmod 444 $R9/o/ro
$G -q plan add over -s $R9/o --to $R9/orepo >/dev/null; $G -q backup over >/dev/null
rm -r $R9/o/photos; echo NEWER > $R9/far/photos/p; ln -s $R9/far/photos $R9/o/photos; rm $R9/o/f; echo KEEP > $R9/far/keep; ln $R9/far/keep $R9/o/f; ln -sfn elsewhere $R9/o/link; chmod 644 $R9/o/ro; echo 22 > $R9/o/ro; chmod 444 $R9/o/ro
$G -q restore over --to $R9/o --overwrite >/dev/null 2>&1
check 'restoring over a folder changes nothing outside it' '[ $? = 0 ] && [ "$(cat $R9/far/photos/p $R9/far/keep | tr "\n" " ")" = "NEWER KEEP " ]'
check 'and puts back folders, files, links and read-only files' '[ ! -L $R9/o/photos ] && [ "$(cat $R9/o/photos/p $R9/o/f $R9/o/ro | tr "\n" " ")" = "old old 1 " ] && [ "$(readlink $R9/o/link)" = f ] && [ ! -w $R9/o/ro -o "$(id -u)" = 0 ]'
rm $R9/o/f; mkfifo $R9/o/f; ($G -q restore over --to $R9/o --overwrite >/dev/null 2>&1 & P9=$!; for i in $(seq 100); do kill -0 $P9 2>/dev/null || break; sleep 0.2; done; kill -9 $P9 2>/dev/null)
check 'a pipe where a file goes does not stop a restore' '[ -f $R9/o/f ] && [ "$(cat $R9/o/f)" = old ]'
# A read-only folder with links in it, all as in the backup: nothing changes, and it does not fail half-way.
mkdir $R9/o/shut; echo s > $R9/o/shut/s; ln -s s $R9/o/shut/link; ln $R9/o/shut/s $R9/o/two; chmod 555 $R9/o/shut; $G -q backup over >/dev/null
tree9() { (cd $R9/o && find . | sort && find . -type l -exec readlink {} \; && find . -type f -exec cksum {} \; | sort && ls -ld shut | cut -c1-10); }
tree9 > $T/tree1; $G -q restore over --to $R9/o --overwrite >/dev/null 2>&1; E9=$?; tree9 > $T/tree2
check 'restoring over the very same files leaves everything there' '[ $E9 = 0 ] && cmp -s $T/tree1 $T/tree2'
# A restore that fails (a damaged backup) puts back what it had moved out of the way.
cp -R $R9/orepo $R9/orepo.whole; chmod -R u+w $R9/orepo; rm $R9/o/two; echo MINE > $R9/far/mine; ln -s $R9/far/mine $R9/o/two; ln -sfn else $R9/o/link; echo CHANGED > $R9/o/f; rm -r $R9/o/photos; ln -s $R9/far/photos $R9/o/photos
find $R9/orepo/data -type f -exec sh -c 'n=$(wc -c < "$1"); head -c $n /dev/zero > "$1"' _ {} \; # (all of it: which file lies at the start of a piece is chance)
$G -q restore over --to $R9/o --overwrite >/dev/null 2>&1; E9=$?
check 'a restore that fails puts back the links it had moved' '[ $E9 != 0 ] && [ "$(readlink $R9/o/two)" = $R9/far/mine ] && [ "$(readlink $R9/o/link)" = else ] && [ "$(readlink $R9/o/photos)" = $R9/far/photos ] && [ "$(cat $R9/far/photos/p)" = NEWER ] && [ "$(cat $R9/far/mine)" = MINE ] && [ -z "$(find $R9/o -name "*gbackup-aside")" ]'
chmod 755 $R9/o/shut; rm -rf $R9/orepo; mv $R9/orepo.whole $R9/orepo
ln -sfn wrong $R9/o/shut/link; chmod 555 $R9/o/shut; $G -q restore over --to $R9/o --overwrite >/dev/null 2>&1
check 'and one that goes well leaves nothing behind, in a read-only folder either' '[ "$(readlink $R9/o/shut/link)" = s ] && [ ! -L $R9/o/photos ] && [ ! -w $R9/o/shut -o "$(id -u)" = 0 ] && [ -z "$(find $R9/o -name "*gbackup-aside")" ]'
chmod 755 $R9/o/shut
check 'a share address is no folder to back up to' '! (cd $R9 && $G -q plan add addr -s $R9/a --to smb://nas/Backups >/dev/null 2>&1) && [ ! -e "$R9/smb:" ]'
printf '%s\n' '[[plan]]' 'name = "s"' 'sources = ["/tmp"]' 'destination = "x"' > $R9/s.toml; mkdir -p $R9/home4 "$R9/smb:/nas"; sed "s|^destination = .*|destination = \"$R9/smb:/nas/b\"|" $R9/s.toml > $R9/home4/config.toml
check 'nor is part of a path, unless it is meant' '(cd $R9 && $G -q plan add slash -s $R9/a --to plain/ >/dev/null 2>&1 && [ -f plain/config ] && for p in nas/Backups "~/Backups" "\\\\nas\\share"; do $G -q plan add part -s $R9/a --to "$p" >/dev/null 2>&1 && exit 1; done; [ ! -e nas ] && $G -q plan add part -s $R9/a --to ./here/b >/dev/null 2>&1 && [ -f here/b/config ])'
check 'a backup already kept in such a folder is red and does not run' '! GBACKUP_HOME=$R9/home4 $G -q backup s >$T/mis.out 2>&1 && grep -q "own disk" $T/mis.out && [ "$(GBACKUP_HOME=$R9/home4 $G -q --json status | j "d[\"plans\"][0][\"health\"]")" = needs_attention ]'
# Small files that hold the backup together, damaged on the drive while this computer has sound copies.
MD=$R9/md; mkdir -p $MD/s; echo one > $MD/s/f; $G -q plan add md -s $MD/s --to $MD/r >/dev/null; for i in 1 2 3; do head -c 40000 /dev/urandom > $MD/s/f$i; $G -q backup md >/dev/null; done
spoil() { chmod u+w "$1"; python3 -c "import sys;b=bytearray(open(sys.argv[1],'rb').read());b[len(b)//2]^=1;open(sys.argv[1],'wb').write(b)" "$1"; }
from_new() { rm -rf $MD/h2 $MD/o2; GBACKUP_HOME=$MD/h2 $G -q connect $MD/r >/dev/null 2>&1; GBACKUP_HOME=$MD/h2 $G -q restore md --to $MD/o2 >/dev/null 2>&1 && diff -r $MD/s $MD/o2 >/dev/null; }
mv $MD/r $MD/away; $G check md > $T/aw 2>&1; mv $MD/away $MD/r; mv $MD/r/config $MD/cfg; $G check md > $T/nc 2>&1; mv $MD/cfg $MD/r/config
check 'a drive that is away and a missing config file are told apart' 'grep -q "is not connected, or another drive" $T/aw && grep -q "config.* is missing from the backup" $T/nc'
for d in index snapshots; do spoil "$(ls -tr $MD/r/$d/* | head -1)"; done; sums() { (cd $MD/r && find . -type f ! -name "gbackup-working*" | sort | xargs shasum); }
check 'damaged lists on the drive are found although this computer has copies' '! $G -q check md --full > $T/md.out 2>&1 && [ "$(health md)" = damaged ] && grep -q "a point in time is damaged" $T/md.out && grep -q "a list of the stored pieces is damaged" $T/md.out'
B9=$(sums); chmod -R a-w $MD/r; check 'a new computer reads all that can be read, from a drive that takes no writing' 'from_new'; chmod -R u+w $MD/r
check 'and nothing of the backup was changed for it' '[ "$(sums)" = "$B9" ]'
rm -r $GBACKUP_HOME/cache; X9=$(ls -tr $MD/r/snapshots/* | head -1); head -c 100 $X9 > $T/x9; cat $T/x9 > $X9; for x in $MD/r/index/*; do head -c 60 $x > $T/x9; cat $T/x9 > $x; done; B9=$(sums)
check 'the same with files cut short, and without copies here' '$G -q restore md --to $MD/o4 >/dev/null 2>&1 && diff -r $MD/s $MD/o4 >/dev/null && [ "$($G -q --json snapshots md 2>/dev/null | j "len(d[\"snapshots\"])")" -ge 1 ] && from_new && [ "$(sums)" = "$B9" ]'
$G -q backup md >/dev/null; check 'the next backup goes on, throws nothing out, and the page stays red' '[ $? = 0 ] && [ "$(health md)" = damaged ] && from_new'
printf x >> "$(ls $MD/r/keys/* | head -1)"; check 'a damaged key is found' '! $G -q check md >/dev/null 2>&1'
# The same, one thing at a time, each from a sound backup of three days.
MR=$R9/mr; mkdir -p $MR/s; $G -q plan add mr -s $MR/s --to $MR/r >/dev/null; for i in 1 2 3; do echo "day $i" > $MR/s/report; head -c 40000 /dev/urandom > $MR/s/f$i; $G -q backup mr >/dev/null; done; cp -Rp $MR/r $MR/r0; cp $GBACKUP_HOME/state/mr.json $MR/state
again() { chmod -R u+w $MR/r; rm -rf $MR/r $MR/o; cp -Rp $MR/r0 $MR/r; cp $MR/state $GBACKUP_HOME/state/mr.json; }; cutoff() { chmod u+w $1; head -c 90 $1 > $T/x9; cat $T/x9 > $1; }
again; cutoff $(ls -tr $MR/r/snapshots/* | tail -1); $G -q restore mr --to $MR/o > $T/mr.out 2>&1; check 'a damaged newest point is read from the copy here, and the page is red' '[ "$(cat $MR/o/report)" = "day 3" ] && [ "$(health mr)" = damaged ]'
again; rm -r $GBACKUP_HOME/cache; cutoff $(ls -tr $MR/r/snapshots/* | tail -1); $G restore mr --to $MR/o > $T/mr.out 2>&1; check 'without a copy the older one is given, and it is said' '[ "$(cat $MR/o/report)" = "day 2" ] && grep -q "cannot be read any more" $T/mr.out && [ "$(health mr)" = damaged ]'
again; rm -rf $GBACKUP_HOME/cache; cutoff $(ls -tr $MR/r/snapshots/* | head -1); P9=$(find $MR/r/data -type f -size +20k | head -1); spoil $P9; $G -q check mr --full > $T/mr.out 2>&1; check 'a damaged piece is found beside a damaged point' 'grep -q "a point in time is damaged" $T/mr.out && grep -q "$(basename $P9 | cut -c1-8)" $T/mr.out'
again; rm -rf $GBACKUP_HOME/cache; rm -f $(ls -tr $MR/r/index/* | tail -1); check 'a list that is missing does not close the backup' '$G -q restore mr --to $MR/o >/dev/null 2>&1 && diff -r $MR/s $MR/o >/dev/null'
look() { $G -q ls mr 2>/dev/null | grep -q report && $G -q find mr report 2>/dev/null | grep -q report && [ "$($G -q --json versions mr "$(cd $MR/s && pwd -P)/report" 2>/dev/null | j "len(d['versions'])")" = 3 ] && rm -rf $MR/usb && mkdir $MR/usb && $G -q recovery-drive mr $MR/usb >/dev/null 2>&1; }
again; cutoff $(ls -tr $MR/r/snapshots/* | tail -1); check 'looking inside, searching, versions and a recovery drive work with a damaged point' look
again; rm -rf $GBACKUP_HOME/cache; rm -f $(ls -tr $MR/r/index/* | tail -1); check 'and with a missing list' look
again; rm -rf $GBACKUP_HOME/cache; bad=0; for p9 in $(find $MR/r/data -type f -size -20k); do again; rm -rf $GBACKUP_HOME/cache; rm -f $p9; n9=$($G -q --json versions mr "$(cd $MR/s && pwd -P)/report" 2>/dev/null | j "len(d['versions'])"); [ "${n9:-0}" -ge 1 ] || bad=$((bad+1)); done; check 'versions of a file are shown though a piece of one point is gone' '[ $bad = 0 ]'
for d in keys index snapshots; do again; chmod 000 $MR/r/$d; $G -q check mr --full >/dev/null 2>&1; r9=$?; chmod 755 $MR/r/$d; check "a folder that cannot be read just now is no damage: $d" '[ $r9 != 0 -o "$(id -u)" = 0 ] && [ "$(health mr)" = protected ]'; done
again; chmod u+w $MR/r/config; : > $MR/r/config; $G -q check mr --full >/dev/null 2>&1; check 'an emptied config file is found' '[ $? != 0 ] && [ "$(health mr)" = damaged ]'
again; rm -f $MR/r/snapshots/*; $G -q check mr --full >/dev/null 2>&1; check 'points in time that are gone are found' '[ $? != 0 ] && [ "$(health mr)" = damaged ]'
again; spoil $MR/r/config; $G -q check mr --full >/dev/null 2>&1; check 'a damaged config file too' '[ $? != 0 ] && [ "$(health mr)" = damaged ]'
again; rm -f $MR/r/config; $G -q check mr --full >/dev/null 2>&1; check 'and one that is missing' '[ $? != 0 ] && [ "$(health mr)" = damaged ]'
again; rm -f $MR/r/keys/*; $G -q check mr --full > $T/mr.out 2>&1; check 'and a missing key' '[ $? != 0 ] && [ "$(health mr)" = damaged ] && grep -q "key of the backup is missing" $T/mr.out'
again; $G -q check mr --full >/dev/null; check 'put right, Verify is content again' '[ $? = 0 ] && [ "$(health mr)" = protected ]'
SP=$R9/sp; mkdir -p "$SP/s/Photos " $SP/s/Photos "$SP/s/Kept " $SP/s/Kept $SP/s/Applications/Utilities $SP/s/Novel.part $SP/s/Scans.tmp; echo x > $SP/s/junk.tmp; for f in Novel.part/ch1 Scans.tmp/a.jpg "Photos /junk" Photos/wedding.jpg Kept/letter Applications/Utilities/letter.docx; do echo x > "$SP/s/$f"; done
$G -q plan add sp -s $SP/s --to "$SP/s/Kept " >/dev/null; $G -q plan filter sp --skip x-place-x >/dev/null
python3 -c "
import os;p='$T/home/config.toml';t=open(p).read();assert '**/x-place-x' in t;open(p,'w').write(t.replace('**/x-place-x',os.path.realpath('$SP/s')+'/Photos '))"
$G -q backup sp >/dev/null; $G -q restore sp --to $SP/o >/dev/null
check 'a left-out folder with a space at its end does not take its neighbour along' '[ ! -e "$SP/o/Photos " ] && [ -f $SP/o/Photos/wedding.jpg ]'
check 'nor does a backup kept in such a folder, and it leaves itself out' '[ ! -e "$SP/o/Kept " ] && [ -f $SP/o/Kept/letter ]'
check 'a folder is not left out for its name ending in .part or .tmp, a file is' '[ -f $SP/o/Novel.part/ch1 ] && [ -f $SP/o/Scans.tmp/a.jpg ] && [ ! -e $SP/o/junk.tmp ]'
check 'letters in a folder called Applications/Utilities are kept' '[ -f $SP/o/Applications/Utilities/letter.docx ]'
if [ "$(uname)" = Darwin ]; then
  mkdir -p $SP/m $SP/f/Library/Caches; hdiutil create -quiet -size 60m -fs APFS -volname GBTfast $SP/m.dmg; hdiutil attach -quiet -nobrowse -mountpoint $SP/m $SP/m.dmg
  python3 -c "
open('$SP/f/Library/Caches/big','wb').truncate(500*10**6)
for i in range(40): open('$SP/f/%d.txt'%i,'w').write(('line %d of a letter\n'%i)*50000)"
  $G -q plan add fast -s $SP/f --to $SP/fr >/dev/null; $G -q fast-restore enable fast $SP/m/fast >/dev/null 2>&1; check 'a fast copy counts neither what is left out nor holes' '[ $? = 0 ]'
  $G -q backup fast >/dev/null; head -c 30000000 /dev/urandom > $SP/m/other; echo new > $SP/f/new.txt
  check 'and goes on when only little is new, however full the disk' '[ "$($G -q --json backup fast 2>/dev/null | j "d[\"backups\"][0][\"fast_restore\"] is not None")" = True ]'
  python3 -c "open('$SP/f/disk.raw','wb').truncate(300*10**6)"; $G -q backup fast >/dev/null; head -c 45000000 /dev/urandom > $SP/f/much
  B9=$(df -k $SP/m | awk 'NR==2{print $4}'); for i in 1 2; do $G -q backup fast >/dev/null 2>&1; done; A9=$(df -k $SP/m | awk 'NR==2{print $4}')
  check 'what does not fit is refused each time, and the disk is not filled' '[ $((B9-A9)) -lt 2000 ] && $G -q --json status | grep -q "\"fast_restore_behind\": true"'
  mkdir $SP/Pods; head -c 70000000 /dev/urandom > $SP/Pods/x; $G -q plan add pods -s $SP/Pods --to $SP/pr >/dev/null; check 'a chosen folder counts whatever its name' '! $G -q fast-restore enable pods $SP/m/pods >/dev/null 2>&1'
  hdiutil detach -quiet -force $SP/m
  mkdir $R9/mac; for f in font ro; do echo x > $R9/mac/$f; head -c 200000 /dev/urandom > $R9/mac/$f/..namedfork/rsrc; xattr -w com.apple.metadata:kMDItemFinderComment note $R9/mac/$f; done; touch -t 202001010101 $R9/mac/ro; chmod 444 $R9/mac/ro
  mkfifo $R9/mac/pipe; xattr -w user.note x $R9/mac/pipe & P9=$!; sleep 1; kill $P9 2>/dev/null; python3 -c "import ctypes,os; l=ctypes.CDLL(None); p=b'$R9/mac/pipe'; l.setxattr(p,b'user.note',b'x',1,0,1)"; chmod 444 $R9/mac/pipe
  $G -q plan add mac -s $R9/mac --to $R9/mrepo >/dev/null; $G -q backup mac >/dev/null; ($G -q restore mac --to $R9/mout >/dev/null 2>&1 & P9=$!; for i in $(seq 100); do kill -0 $P9 2>/dev/null || break; sleep 0.2; done; kill -9 $P9 2>/dev/null && touch $R9/hung)
  check 'a read-only pipe with a mark does not stop a restore' '[ ! -e $R9/hung ] && [ -p $R9/mout/pipe ]'
  check 'a resource fork comes back whole' 'cmp -s $R9/mac/font/..namedfork/rsrc $R9/mout/font/..namedfork/rsrc'
  check 'and so do the marks of a read-only file, with its date' 'cmp -s $R9/mac/ro/..namedfork/rsrc $R9/mout/ro/..namedfork/rsrc && [ "$(xattr -p com.apple.metadata:kMDItemFinderComment $R9/mout/ro)" = note ] && [ "$(stat -f "%Lp %m" $R9/mout/ro)" = "$(stat -f "%Lp %m" $R9/mac/ro)" ]'
  chmod 644 $R9/mout/ro; head -c 300000 /dev/urandom > $R9/mout/ro/..namedfork/rsrc; chmod 444 $R9/mout/ro; head -c 300000 /dev/urandom > $R9/mout/font/..namedfork/rsrc; $G -q restore mac --to $R9/mout --overwrite >/dev/null 2>&1
  check 'a longer resource fork is replaced whole' 'cmp -s $R9/mac/ro/..namedfork/rsrc $R9/mout/ro/..namedfork/rsrc && cmp -s $R9/mac/font/..namedfork/rsrc $R9/mout/font/..namedfork/rsrc'
  # The drive goes away and leaves an empty folder that can be written to.
  mkdir -p $R9/mnt $R9/many; python3 -c "
for d in range(20000): open('$R9/many/%d'%d,'w').write(str(d))"
  hdiutil create -quiet -size 300m -fs HFS+ -volname GBTgone $R9/gone.dmg; hdiutil attach -quiet -nobrowse -mountpoint $R9/mnt $R9/gone.dmg
  $G -q plan add gone -s $R9/many --to $R9/mnt/repo >/dev/null; $G -q backup gone >/dev/null
  bad=0; for w in 0.3 0.7 1.1; do
    head -c 3000000 /dev/urandom > $R9/many/new; GBACKUP_WAIT_SECS=2 $G -q backup gone >/dev/null 2>&1 & P9=$!; sleep $w; hdiutil detach -quiet -force $R9/mnt; wait $P9; E9=$?
    [ -z "$(find $R9/mnt -type f 2>/dev/null)" ] || bad=$((bad+1))
    hdiutil attach -quiet -nobrowse -mountpoint $R9/mnt $R9/gone.dmg
    rm -rf $R9/gout$w; $G -q restore gone --to $R9/gout$w >/dev/null 2>&1; [ $E9 != 0 ] || cmp -s $R9/many/new $R9/gout$w/new || bad=$((bad+1))
  done; check 'a drive that goes away never makes a backup on the computer own disk, nor a false success' '[ $bad = 0 ]'
  hdiutil detach -quiet -force $R9/mnt
fi
# Review M (Dec 31, 2026).
M=$T/rm; mkdir -p $M/a $M/b $M/f $M/Pods $M/p/Pods $M/p/venv/lib/python3.12 $M/p/venv/notes; echo a > $M/a/a; echo b > $M/b/b; echo k > $M/f/keep; echo l > $M/f/letter; echo o > $M/p/Pods/orca.jpg; echo n > $M/p/venv/notes/n; echo x > $M/p/venv/lib/python3.12/x
$G -q plan add rma -s $M/a --to $M/r >/dev/null; $G -q plan rename rma rmb >/dev/null; ln -s $M/r $M/rl; check 'a new backup cannot take over the points in time of a renamed one' '! $G -q plan add rma -s $M/b --to $M/rl >/dev/null 2>&1 && ! $G -q plan add rma -s $M/b --to $M/r/ >/dev/null 2>&1 && $G -q plan add rma -s $M/b --to $M/r2 >/dev/null'
$G -q plan add rms -s $M/a --to $M/rs/ >/dev/null; $G -q backup rms >/dev/null; check 'connecting to a folder written with a slash at the end' '$G -q connect $M/rs >/dev/null'
$G -q plan add rmf -s $M/f --to $M/fr --fast-restore $M/ff >/dev/null; chmod 0 $M/f/letter
$G backup rmf 2>&1 >/dev/null | while read -r l; do case "$l" in *"Backing up to the destination"*) chmod 644 $M/f/letter;; esac; done
$G -q restore rmf --to $M/fo >/dev/null; check 'a file the fast copy missed comes back from the destination' '[ "$(cat $M/fo/letter)" = l ]'
$G -q plan add rmp -s $M/p --to $M/pr >/dev/null; $G -q backup rmp >/dev/null; $G -q restore rmp --to $M/po >/dev/null; check 'own folders called Pods and venv are kept, the tools own files are not' '[ -f $M/po/Pods/orca.jpg ] && [ -f $M/po/venv/notes/n ] && [ ! -e $M/po/venv/lib/python3.12 ]'
$G -q plan add rmc -s $M/a --to $M/cr >/dev/null; GBACKUP_TEST_SNAPSHOT_TIME='2032-01-01T12:00:00Z[UTC]' $G -q backup rmc >/dev/null; for i in 1 2 3 4 5; do echo $i > $M/a/a; $G -q backup rmc >/dev/null; done
check 'one backup dated in the future does not push out the others' '[ "$($G -q --json snapshots rmc | j "len(d[\"snapshots\"])")" = 6 ]'
# A pair made by an older version: neither thins out the other's points any more.
$G -q plan add twa -s $M/a --to $M/tr --keep recent:1d:0w >/dev/null; $G -q plan add twb -s $M/b --to $M/tr --keep recent:1d:0w >/dev/null; python3 - $GBACKUP_HOME/config.toml <<'P'
import sys; f=sys.argv[1]; t=open(f).read(); a='name = "twb"\n'; assert t.count(a)==1; open(f,'w').write(t.replace(a,a+'snapshot_tag = "twa"\n'))
P
for i in 1 2 3 4; do echo $i > $M/a/a; $G -q backup twa >/dev/null; echo $i > $M/b/b; $G -q backup twb >/dev/null; done; check 'two backups under one mark are not thinned out' '[ "$($G -q --json snapshots twa | j "len(d[\"snapshots\"])")" = 8 ] && $G cleanup twb 2>&1 | grep -q "same name in the same folder"'
# A check finds damage while a clean-up is under way (held, as a slow drive or a sleeping computer would).
mkdir $M/d; $G -q plan add rmd -s $M/d --to $M/dr --keep recent:1d:0w >/dev/null; for i in 1 2 3; do head -c 3000000 /dev/urandom > $M/d/f; $G -q backup rmd >/dev/null; done
python3 - $M/dr/data <<'P'
import os,sys; f=max((os.path.join(d,n) for d,_,s in os.walk(sys.argv[1]) for n in s),key=os.path.getsize); os.chmod(f,0o644); g=open(f,'r+b'); g.seek(500000); g.write(b'\0'*64)
P
held=0; for i in 1 2 3 4 5 6; do
  python3 -c "import json; f='$GBACKUP_HOME/state/rmd.json'; d=json.load(open(f)); d['last_cleanup_unix']=None; d['check_problem']=None; json.dump(d,open(f,'w'))"
  n0=$(grep -c 'rmd. clean-up.*started' $GBACKUP_HOME/logs/gbackup.log); $G -q cleanup rmd >/dev/null 2>&1 & P9=$!
  while [ $(grep -c 'rmd. clean-up.*started' $GBACKUP_HOME/logs/gbackup.log) = $n0 ] && kill -0 $P9 2>/dev/null; do :; done
  kill -STOP $P9 2>/dev/null; $G -q check rmd --full >/dev/null 2>&1; kill -0 $P9 2>/dev/null && held=1; kill -CONT $P9 2>/dev/null; wait $P9 2>/dev/null; [ $held = 1 ] && break
done; check 'damage found during a clean-up stays on show' '[ $held = 1 ] && [ "$($G -q --json status | j "[p[\"health\"] for p in d[\"plans\"] if p[\"plan\"][\"name\"]==\"rmd\"][0]")" = damaged ]'
# Review O (Jan 1, 2027).
O=$T/ro; mkdir -p $O/s $O/usb; for i in 1 2 3; do head -c 1500000 /dev/urandom > $O/s/f$i; done; $G -q plan add roa -s $O/s --to $O/r >/dev/null; perl -0pi -e 's/(name = "roa".*?\nretries = )\d+/${1}1/s' $GBACKUP_HOME/config.toml; $G -q backup roa >/dev/null; rm $O/s/f1; $G -q backup roa >/dev/null
due() { python3 -c "import json; f='$GBACKUP_HOME/state/roa.json'; d=json.load(open(f)); d['last_cleanup_unix']=None; json.dump(d,open(f,'w'))"; }
bad=0
for d in snapshots index data; do for w in cleanup backup; do due; chmod 300 $O/r/$d; $G -q $w roa >/dev/null 2>&1; chmod 700 $O/r/$d; $G -q $w roa >/dev/null 2>&1; done; done
for id in $($G -q --json snapshots roa | j "' '.join(s['id'] for s in d['snapshots'])" | tr ' ' '\n'); do rm -rf $O/o; $G -q restore roa $id --to $O/o >/dev/null 2>&1 || bad=$((bad+1)); done
check 'a folder of the backup that cannot be read for a moment costs nothing' '[ $bad = 0 ] && $G -q check roa --full >/dev/null && [ "$($G -q --json snapshots roa | j "len(d[\"snapshots\"])")" -ge 2 ]'
# The folder of the points, or another one, is not there for a moment: an older point must live through it.
bad=0; for d in snapshots index data; do head -c 1500000 /dev/urandom > $O/s/f2; $G -q backup roa >/dev/null; due; mv $O/r/$d $O/aside; $G -q backup roa >/dev/null 2>&1; due; $G -q cleanup roa >/dev/null 2>&1; [ -d $O/r/$d ] && cp -Rpn $O/r/$d/ $O/aside/ 2>/dev/null; rm -rf $O/r/$d; mv $O/aside $O/r/$d; $G -q backup roa >/dev/null 2>&1; done
for id in $($G -q --json snapshots roa | j "' '.join(s['id'] for s in d['snapshots'])" | tr ' ' '\n'); do rm -rf $O/o; $G -q restore roa $id --to $O/o >/dev/null 2>&1 || bad=$((bad+1)); done
check 'a folder of the backup that is not there for a moment costs nothing' '[ $bad = 0 ] && $G -q check roa --full >/dev/null'
# The list of points is empty although the backup is there: a share that is only half back. And the whole folder empty: not mounted.
bad=0; for w in cleanup backup; do due; mv $O/r/snapshots $O/aside; mkdir $O/r/snapshots; $G -q cleanup roa >/dev/null 2>&1 && bad=$((bad+1)); rm -rf $O/r/snapshots; mv $O/aside $O/r/snapshots; $G -q $w roa >/dev/null 2>&1; done
check 'a clean-up that does not see the newest point stops, and the page says so' '[ $bad = 0 ] && [ "$($G -q --json status | j "[p[\"health\"] for p in d[\"plans\"] if p[\"plan\"][\"name\"]==\"roa\"][0]")" = damaged ] && $G -q check roa --full >/dev/null'
due; mv $O/r $O/r-away; mkdir $O/r; $G -q cleanup roa >/dev/null 2>&1; E9=$?; n9=$(find $O/r -type f | wc -l); rm -r $O/r; mv $O/r-away $O/r
check 'an empty folder where the share is not connected is no backup to clean up' '[ $E9 != 0 ] && [ $n9 -eq 0 ] && $G -q check roa --full >/dev/null && $G -q restore roa --to $O/o8 >/dev/null && diff -r $O/s $O/o8 >/dev/null'
mkdir $O/r/data/@eaDir; chmod 000 $O/r/data/@eaDir; $G -q backup roa >/dev/null 2>&1; check 'a folder that is none of ours does not stop it' '[ $? = 0 ]'; chmod 700 $O/r/data/@eaDir
$G -q recovery-drive roa $O/usb >/dev/null; RD="$O/usb/GBackup Recovery/backup"; n9=$(ls "$RD/snapshots" | wc -l); rm -f "$(find "$RD/data" -type f -size +1000k | head -1)"; $G -q recovery-drive roa $O/usb >/dev/null 2>&1; E9=$?
GBACKUP_HOME=$O/h $G -q connect $O/usb >/dev/null; GBACKUP_HOME=$O/h $G -q restore roa --to $O/rd >/dev/null 2>&1; check 'a recovery drive that lost a piece is made whole before it is called ready' '[ $E9 = 0 ] && diff -r $O/s $O/rd >/dev/null && [ "$(ls "$RD/snapshots" | wc -l)" = $n9 ]'
# A recovery drive that holds older points, which the backup has thinned out since, one of them damaged: still good, and never to be deleted.
mkdir $O/s2 $O/usb2; $G -q plan add rob -s $O/s2 --to $O/r2 --keep all >/dev/null; for i in 1 2 3 4 5; do rm -f $O/s2/*; head -c 1200000 /dev/urandom > $O/s2/d$i; $G -q backup rob >/dev/null; done; $G -q recovery-drive rob $O/usb2 >/dev/null; $G -q plan keep rob recent:1d:0w >/dev/null; $G -q cleanup rob >/dev/null
RD="$O/usb2/GBackup Recovery/backup"; n8=$(ls "$RD/snapshots" | wc -l); m8=$(ls $O/r2/snapshots | wc -l); bad=0; for p in $(cd "$RD" && find data -type f -size +1000k); do cp -Rp $O/usb2 $O/usb3; rm -f "$O/usb3/GBackup Recovery/backup/$p"; $G -q recovery-drive rob $O/usb3 > $O/rd.txt 2>&1 || bad=$((bad+1)); grep -qi "delete the folder" $O/rd.txt && bad=$((bad+1)); [ "$(ls "$O/usb3/GBackup Recovery/backup/snapshots" | wc -l)" -eq $n8 ] || bad=$((bad+1)); rm -rf $O/h3 $O/o3; GBACKUP_HOME=$O/h3 $G -q connect $O/usb3 >/dev/null; GBACKUP_HOME=$O/h3 $G -q restore rob --to $O/o3 >/dev/null 2>&1; diff -r $O/s2 $O/o3 >/dev/null || bad=$((bad+1)); rm -rf $O/usb3; done
check 'a recovery drive with a damaged older point of its own stays good, and keeps every point' '[ $bad = 0 ] && [ $n8 -gt $m8 ]'
case "$T" in /var/folders/*/T/tmp.*|/tmp/tmp.*) rm -rf "$T";; esac
if [ $fail = 0 ]; then echo 'ALL PASSED'; else echo "$fail FAILED"; exit 1; fi
