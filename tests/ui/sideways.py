from wide import *
start()
wtab('music'); s('0'); tap(210,62,1.2); s('1'); tap(290,62,1.2); s('2'); tap(395,62,1.2); s('3')
wtab('youtube'); s('4'); wtab('watch'); s('5'); wtab('read'); s('6'); tap(210,62,1.2); s('7'); wtab('settings'); s('8')
drag(500,250,500,60); s('9')
go({"to":"show","id":1224},3); s('10'); drag(500,250,500,60); s('11'); back(1.5)
go({"to":"manga","id":1220},2.5); s('12'); drag(500,250,500,60); s('13'); back(1.5); tap(760,62,1.5); s('14'); back(1.5)
wtab('music'); tap(700,310,2); s('15')
print(alive(),log('panic|broke')); sheet()
