#!/bin/zsh
# End-to-end test of the gbackup CLI on macOS/Linux. Uses only a temp folder; no keychain.
cd "${0:A:h}/.."
G=$PWD/target/release/gbackup
T=$(mktemp -d); export GBACKUP_HOME=$T/home GBACKUP_PASSWORD=test-pass-123 GBACKUP_NO_KEYCHAIN=1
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

mkdir -p $T/hist; echo one > $T/hist/a.txt
$G plan add hist -s $T/hist --to $T/histrepo --keep all >/dev/null
for d in $(seq 40 -1 1); do GBACKUP_TEST_SNAPSHOT_TIME="$(date -u -v-${d}d +%Y-%m-%dT12:00:00Z)[UTC]" $G -q backup hist >/dev/null 2>&1; done
$G -q backup hist >/dev/null
BEFORE=$($G -q --json snapshots hist | j 'len(d["snapshots"])')
$G -q plan keep hist recent:10d:2w >/dev/null
KEPT=$($G -q --json cleanup hist --preview | j 'd["cleanup"]["kept"]')
check 'preview removes nothing' '[ "$($G -q --json snapshots hist | j "len(d[\"snapshots\"])")" = $BEFORE ]'
$G -q cleanup hist >/dev/null
AFTER=$($G -q --json snapshots hist | j 'len(d["snapshots"])'); echo "      $BEFORE points in time, $AFTER after clean-up"
check 'clean-up thins history as previewed' '[ $AFTER = $KEPT ] && [ $AFTER -lt $BEFORE ] && [ $AFTER -ge 3 ]'
$G -q check hist --full >/dev/null; check 'backup verifies after clean-up' '[ $? = 0 ]'
$G -q restore hist --to $T/histout >/dev/null; check 'newest restore intact after clean-up' '[ "$(cat $T/histout/a.txt)" = one ]'

case "$T" in /var/folders/*/T/tmp.*|/tmp/tmp.*) rm -rf "$T";; esac
if [ $fail = 0 ]; then echo 'ALL PASSED'; else echo "$fail FAILED"; exit 1; fi
