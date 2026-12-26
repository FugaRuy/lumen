exec(open('/tmp/w/r28d.py').read().split("menu(); tap(98,628,2.5)")[0])
menu(); tap(98,628,2.5); shot('u0'); print([w[0] for w in words('u0')][:12])
# Russian; then it's gone; then a file of your own
tap(100,752,1.2); tap(60,752,3); shot('u1')
menu(); time.sleep(.5); shot('u2')
w=[x for x in words('u2') if 'Find more' in x[0]]; print(w); tap(98,w[0][2],2); shot('u3')
w=[x for x in words('u3') if 'English 4' in x[0]]; print(w); tap(60,w[0][2],3); shot('u4')
w=[x for x in words('u4') if 'file on your' in x[0]]; print(w); 
if w: tap(120,w[0][2],3); shot('u5')
# timing, then leave and come back
back(2); go({"to":"play","id":9009},7); shot('u6'); menu(); shot('u7')
print(log('panic|broke|subtitle'))
sheet('u',*['u%d'%i for i in range(8)])
