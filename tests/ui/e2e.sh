# the engine against pretend sites: manga, export, tracking
cd /home/claude/lumen; B=target/debug/lumen; ok=0
rm -rf /tmp/e2e; mkdir -p /tmp/e2e/a /tmp/e2e/t
pkill -f manga_mock.py; sleep 1; python3 tests/manga_mock.py >/tmp/e2e/mock.txt 2>&1 & M=$!
LUMEN_DATA=/tmp/e2e/a LUMEN_PORT=8786 $B --no-browser >/tmp/e2e/a.txt 2>&1 & A=$!
python3 tests/track_mock.py 9950 8787 >/tmp/e2e/tm.txt 2>&1 & T=$!
LUMEN_DATA=/tmp/e2e/t LUMEN_PORT=8787 LUMEN_TRACK_MOCK=http://127.0.0.1:9950 $B --no-browser >/tmp/e2e/t.txt 2>&1 & C=$!
for i in $(seq 30); do sleep 1; curl -s http://127.0.0.1:8786/api/info >/dev/null && curl -s http://127.0.0.1:8787/api/info >/dev/null && break; done
echo "== manga"; LUMEN_URL=http://127.0.0.1:8786 LUMEN_DATA=/tmp/e2e/a timeout 200 python3 tests/manga_e2e.py > /tmp/e2e/m.log 2>&1; echo "exit $?"; grep -c PASS /tmp/e2e/m.log; grep -E "FAIL|Error|->" /tmp/e2e/m.log | tail -5
echo "== export"; LUMEN_URL=http://127.0.0.1:8786 LUMEN_DATA=/tmp/e2e/a timeout 200 python3 tests/export_e2e.py > /tmp/e2e/x.log 2>&1; echo "exit $?"; tail -4 /tmp/e2e/x.log
echo "== track"; LUMEN_URL=http://localhost:8787 MOCK_URL=http://127.0.0.1:9950 LUMEN_DATA=/tmp/e2e/t timeout 150 python3 tests/track_e2e.py > /tmp/e2e/tr.log 2>&1; echo "exit $?"; tail -4 /tmp/e2e/tr.log
kill $M $A $T $C
