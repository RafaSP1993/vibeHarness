import os, sys, time
p = os.path.join(os.path.dirname(os.path.abspath(__file__)), 'beat-' + sys.argv[1] + '.txt')
for _ in range(400):
    open(p, 'a').write('x'); time.sleep(0.25)
