#!/bin/bash
# Tracking from end to end with pretend services: bash tests/track_e2e.sh path/to/lumen
cd "$(dirname "$0")/.." || exit 1
D=$(mktemp -d); M=9961; P=8699
python3 tests/track_mock.py $M $P & echo $! > "$D/mock"
LUMEN_DATA="$D/data" LUMEN_PORT=$P LUMEN_HEADLESS=1 LUMEN_TRACK_MOCK=http://127.0.0.1:$M "$1" > "$D/lumen.log" 2>&1 & L=$!
for _ in $(seq 40); do curl -s "http://localhost:$P/api/info" > /dev/null && break; sleep .5; done
MOCK_URL=http://127.0.0.1:$M LUMEN_URL=http://localhost:$P LUMEN_DATA="$D/data" MOCK_STOP="kill \$(cat $D/mock)" \
  MOCK_START="python3 tests/track_mock.py $M $P & echo \$! > $D/mock; wait" timeout 240 python3 tests/track_e2e.py; R=$?
kill $L "$(cat "$D/mock")" 2>/dev/null
[ $R = 0 ] || tail -30 "$D/lumen.log"
rm -rf "$D"; exit $R
