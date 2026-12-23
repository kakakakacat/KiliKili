import sys,re
pk={};prov={}
for r in ('main','community'):
    for b in open('idx/'+r,encoding='utf8').read().split('\n\n'):
        d={l[0]:l[2:] for l in b.split('\n') if len(l)>1 and l[1]==':'}
        if 'P' not in d: continue
        d['r']=r; pk.setdefault(d['P'],d)
        for p in d.get('p','').split(): prov.setdefault(re.split('[=<>~]',p)[0],d['P'])
have={l.strip() for l in open('have.txt')}
def has(so): return so in have or any(h.startswith(so) for h in have)
todo=[prov['so:libmpv.so.2']]; out=[]
while todo:
    n=todo.pop()
    if n in out: continue
    out.append(n)
    for x in pk[n].get('D','').split():
        x=re.split('[=<>~]',x)[0]
        if x.startswith('so:') and not has(x[3:]) and x in prov: todo.append(prov[x])
for n in out: print('%s/%s-%s.apk'%(pk[n]['r'],n,pk[n]['V']), pk[n].get('S'))
