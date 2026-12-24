#!/usr/bin/env bash
# The quick phone test of .github/workflows/sources.yml.
python3 tests/sources_mock.py dist/testsource.apk >/tmp/mock.log 2>&1 &
mock=$!; sleep 1
python3 -u android/sources-test.py dist/Lumen.apk dist/testsource.apk $(ls dist/suwayomi.apk dist/kavita.apk 2>/dev/null); r=$?
kill $mock; exit $r
