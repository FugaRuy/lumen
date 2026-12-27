# A title that answers after you went on to another one: nothing of it may land on the page you're on now.
from ui import *
sh("pkill -f 'tests/[c]atmock.py'; pkill -x lumen-preview; rm -rf /tmp/mky; cp -r /tmp/shb /tmp/mky"); time.sleep(.5)
up('/tmp/mky', wait=10); tap(300, 300, .5); back(); back()
bad = []
def want(ok, what): print('ok ' if ok else 'BAD', what); ok or bad.append(what)
go({"to": "show", "type": "movie", "id": "zzm77", "name": "Slow film"}, 2)
go({"to": "show", "type": "series", "id": "zzs9", "name": "Quick show"}, 3.5); shot('l1'); a = texts('l1')
time.sleep(7); shot('l2'); b = texts('l2')
want('Undertow' in a and 'Quick' in a, 'the second title is there with its seasons')
want('Undertow' in b and 'Quick' in b and 'Couldn' not in b, 'and still is after the first one answered')
go({"to": "show", "type": "movie", "id": "zzm77", "name": "Slow film"}, 2)
go({"to": "source", "id": 996}, 9); shot('l3'); want('Machines' in texts('l3') and 'lighthouse' not in texts('l3') and 'Couldn' not in texts('l3'), 'a podcast keeps its own page too')
want(alive() and not log('panic|broke'), 'no crash'); print('ALL GOOD' if not bad else f'{len(bad)} BAD'); sys.exit(bool(bad))
