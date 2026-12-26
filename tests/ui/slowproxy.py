# slowproxy.py LISTEN TARGET DELAY_MS KBIT [LOSS%]  — a bad connection between Lumen and a pretend site
import asyncio, sys, random
L,T,D,K=int(sys.argv[1]),int(sys.argv[2]),float(sys.argv[3])/1000,float(sys.argv[4])*125
LOSS=float(sys.argv[5]) if len(sys.argv)>5 else 0
free=[0.0]
async def pump(r,w,slow):
    loop=asyncio.get_event_loop()
    try:
        while True:
            b=await r.read(16384)
            if not b: break
            if slow:
                now=loop.time(); free[0]=max(free[0],now)+len(b)/K; await asyncio.sleep(free[0]-now)
            w.write(b); await w.drain()
    except Exception: pass
    try: w.close()
    except Exception: pass
async def on(r,w):
    await asyncio.sleep(D*2)               # connecting: there and back
    if random.random()*100<LOSS: w.close(); return
    try: r2,w2=await asyncio.open_connection('127.0.0.1',T)
    except Exception: w.close(); return
    await asyncio.sleep(D*2)
    await asyncio.gather(pump(r,w2,False),pump(r2,w,True))
async def main():
    s=await asyncio.start_server(on,'127.0.0.1',L); await s.serve_forever()
asyncio.run(main())
