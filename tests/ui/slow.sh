# slow.sh on DELAY KBIT LOSS | off
cd /tmp/w; pkill -f '/tmp/w/[y]tmock.py'; pkill -f '/tmp/w/[p]odmock.py'; pkill -f 'tests/[c]atmock.py'; pkill -f '[s]lowproxy.py'; pkill -f '/tmp/w/bad/[a-z]*.py'; sleep .4
[ "$1" = off ] && exit
mkdir -p bad; cp covers.py bad/ 2>/dev/null
sed 's/9973),/19973),/' ytmock.py | sed 's/, *9973)/, 19973)/' > bad/ytmockb.py; sed 's/("127.0.0.1",9970)/("127.0.0.1",19970)/' podmock.py > bad/podmockb.py; cp /home/claude/lumen/tests/covers.py bad/covers.py 2>/dev/null; sed "s/9974)/19974)/" /home/claude/lumen/tests/catmock.py > bad/catmockb.py
for m in ytmockb podmockb catmockb; do setsid python3 /tmp/w/bad/$m.py >/tmp/w/bad/$m.log 2>&1 </dev/null & done
for p in 9973 9970 9974; do setsid python3 /tmp/w/slowproxy.py $p 1$p $2 $3 $4 >/dev/null 2>&1 </dev/null & done
sleep 1
