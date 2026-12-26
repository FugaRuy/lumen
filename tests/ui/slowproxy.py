# python3 slowproxy.py LISTEN TARGET SECONDS : forwards after a wait (/tmp/slow holds the seconds, when it's there)
import socket,threading,sys,time,os
L,T,W=int(sys.argv[1]),int(sys.argv[2]),float(sys.argv[3])
def wait():
    try: return float(open('/tmp/slow').read())
    except Exception: return W
def pipe(a,b,slow):
    try:
        while True:
            d=a.recv(65536)
            if not d: break
            if slow: time.sleep(wait())
            b.sendall(d)
    except OSError: pass
    for x in (a,b):
        try: x.shutdown(2)
        except OSError: pass
def one(c):
    try: s=socket.create_connection(('127.0.0.1',T))
    except OSError: c.close(); return
    threading.Thread(target=pipe,args=(c,s,True),daemon=True).start(); pipe(s,c,False)
l=socket.create_server(('127.0.0.1',L)); 
while True: c,_=l.accept(); threading.Thread(target=one,args=(c,),daemon=True).start()
