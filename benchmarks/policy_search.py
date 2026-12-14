"""Offline weighted tardiness experiment. Replay uses only Python's standard library."""
import argparse
import hashlib
import json
import math
import random
import statistics
import time
from pathlib import Path

SPLITS = {"train":range(12), "validation":range(20,28), "test":range(40,52)}
WEIGHTS = [0.4,0.75,0.35]
DIRECT = ["direct",[]]
FIXED = [DIRECT, ["atc",[]], ["static",WEIGHTS], ["adaptive",WEIGHTS]]
WORK = 650

def workload(site,day=0):
    import scheduling_craft as sc
    rng=random.Random(700001+site)
    n=18+site%7
    jobs=[dict(processing_time=rng.randint(1,14),weight=rng.randint(1,9),
               due_date=rng.randint(5,45)) for _ in range(n)]
    for d in range(day):
        jobs[5+d]["weight"]+=3
        jobs.append(dict(processing_time=4+d,weight=7,due_date=15))
    return sc.parallel.WeightedTardiness(jobs,2+site%3+int(day==3),sum(x["processing_time"] for x in jobs))

def dispatch(p,policy,prefix=None):
    name,weights=policy
    rows=[list(row) for row in prefix] if prefix else [[] for _ in range(p.machines)]
    lengths=[sum(p.jobs[j["job"]]["processing_time"] for j in r) for r in rows]
    pending=set(range(len(p.jobs)))-{v["job"] for r in rows for v in r}
    avg=sum(x["processing_time"] for x in p.jobs)/len(p.jobs)
    while pending:
        k=min(range(p.machines), key=lengths.__getitem__)
        at=lengths[k]
        def priority(i):
            j=p.jobs[i]
            w,t=j["weight"],j["processing_time"]
            slack=(j["due_date"]-at-t)/avg
            rate=w*avg/t
            if name=="atc":
                return rate*math.exp(-max(0,slack)/2),-i
            a,b,c=weights
            if name=="adaptive":
                c*=2-len(pending)/len(p.jobs)
            scale,mode=(map(int,name.split("-")) if "-" in name else (2,0))
            tail=[max(0,-slack), max(0,t/avg-slack), 1/(1+max(slack,0))][mode]
            return -a*slack+b*rate*math.exp(-max(0,slack)/scale)+c*w*tail,-i
        i=max(pending,key=priority)
        pending.remove(i)
        rows[k].append(dict(job=i,start_time=at))
        lengths[k]+=p.jobs[i]["processing_time"]
    return dict(schedule=rows)

def measure(site,policy):
    import scheduling_craft as sc
    p=workload(site)
    t=time.perf_counter()
    limits=sc.Limits(seconds=2,seed=site,max_moves=WORK)
    start=sc.construct(p,limits=limits)
    sol=start.solution
    if policy!=DIRECT:
        alt=dispatch(p,policy)
        a=sc.check(p,alt)
        if not a.feasible:raise ValueError("invalid dispatch")
        if a.objective<start.objective:sol=alt
    left=max(0,WORK-start.stats.moves)
    r=sc.improve(p,sol,limits=sc.Limits(seconds=max(0,2-(time.perf_counter()-t)),seed=site,max_moves=left))
    elapsed=time.perf_counter()-t
    checked=sc.check(p,r.solution)
    if not checked.feasible or checked.objective!=r.objective or r.objective>start.objective or elapsed>=2:
        raise ValueError("invalid, regressed or late")
    return dict(site=site,cost=r.objective,initial=start.objective,moves=r.stats.moves+start.stats.moves,
                first=start.stats.first_feasible_seconds,seconds=elapsed)

def evaluate(policy,split):
    return dict(policy=policy,split=split,rows=[measure(i,policy) for i in SPLITS[split]])

def rank(row,control):
    if [r["site"] for r in row["rows"]]!=list(SPLITS[row["split"]]):raise ValueError("split mismatch")
    ratios=[(r["cost"]-c["cost"])/max(1,c["cost"]) for r,c in zip(row["rows"],control["rows"])]
    return statistics.mean(ratios),max(ratios)

def select(rows):
    return min(rows,key=lambda r:rank(r,rows[0]))

def operational(winner):
    import scheduling_craft as sc
    out=[]
    for site in range(70,76):
        prev=None
        for day in range(4):
            p=workload(site,day)
            frozen=[r[:1] for r in (prev or [])]
            frozen.extend([] for _ in range(p.machines-len(frozen)))
            def assignment(rows):
                return {j["job"]:k for k,r in enumerate(rows) for j in r}
            prior=assignment(prev or [])
            for arm in ("cold","repair","previous_settings","selected"):
                begin=time.perf_counter()
                prefix=prev+([[]] * (p.machines-len(prev))) if arm=="repair" and prev else frozen
                policy={"cold":["atc",[]],"repair":["atc",[]],"previous_settings":FIXED[2],"selected":winner}[arm]
                # The native solver has no frozen-job field. Solve only the
                # unstarted suffix and charge real prefix times on restoration.
                if policy==DIRECT:
                    unstarted=sorted(set(range(len(p.jobs)))-assignment(frozen).keys())
                    q=sc.parallel.WeightedTardiness([p.jobs[i] for i in unstarted],p.machines,p.horizon)
                    sr=sc.solve(q,limits=sc.Limits(max_moves=WORK))
                    rows=[list(r) for r in frozen]
                    for k,r in enumerate(sr.solution["schedule"]):
                        shift=sum(p.jobs[v["job"]]["processing_time"] for v in rows[k])
                        rows[k].extend(dict(job=unstarted[v["job"]],start_time=shift+v["start_time"]) for v in r)
                else:
                    rows=dispatch(p,policy,prefix)["schedule"]
                a=sc.check(p,dict(schedule=rows))
                if not a.feasible or any(r[:len(f)]!=f for r,f in zip(rows,frozen)):
                    raise ValueError("frozen prefix violation")
                new=assignment(rows)
                out.append(dict(site=site,day=day,arm=arm,cost=a.objective,changed=sum(prior[j]!=new[j] for j in prior),
                                first=time.perf_counter()-begin,frozen=len(assignment(frozen)),stability_cost=None))
                if arm=="selected":following=rows
            prev=following
    return out

def run():
    import numpy as np
    from scipy.optimize import Bounds
    from fcmaes.cmaes import Cmaes
    screen=[evaluate(p,"train") for p in FIXED+[[f"{s}-{m}",WEIGHTS] for s in (1,3) for m in range(3)]]
    shortlist=sorted(screen[4:],key=lambda r:rank(r,screen[0]))[:2]
    history=[]
    for template in shortlist:
        for seed in [41,97]:
            for method in ("cma","random"):
                rng=np.random.default_rng(seed)
                opt=Cmaes(bounds=Bounds(np.zeros(3),np.ones(3)),x0=np.array(WEIGHTS),input_sigma=.25,
                          popsize=8,max_evaluations=96,rg=rng,randn=lambda *shape:rng.standard_normal(shape))
                t=time.perf_counter()
                seen=set()
                for _ in range(12):
                    xs=opt.ask() if method=="cma" else rng.random((8,3))
                    values=[]
                    for x in xs:
                        while tuple(x) in seen:
                            x[:]=rng.random(3)
                        seen.add(tuple(x))
                        a=evaluate([template["policy"][0],x.tolist()],"train")
                        a.update(seed=seed,method=method)
                        history.append(a)
                        values.append(rank(a,screen[0])[0])
                    if method=="cma":opt.tell(np.array(values),xs)
                    if time.perf_counter()-t>120:raise TimeoutError("paired search ceiling")
    proposals=best_by_arm(history,screen[0])
    validation=[evaluate(p,"validation") for p in FIXED+proposals]
    winner=select(validation)["policy"]
    freeze=hashlib.sha256(json.dumps(winner).encode()).hexdigest()
    test=[evaluate(p,"test") for p in [DIRECT,winner]]
    return dict(screen=screen,history=history,validation=validation,winner=winner,frozen_sha256=freeze,
                test=test,days=operational(winner))

def best_by_arm(history,base):
    groups={}
    for h in history:
        groups.setdefault((h["policy"][0],h["method"]),[]).append(h)
    return [min(g,key=lambda a:rank(a,base))["policy"] for g in groups.values()]

def replay(data):
    screen,h,v,t=[data[k] for k in ("screen","history","validation","test")]
    templates=[x["policy"][0] for x in sorted(screen[4:],key=lambda r:rank(r,screen[0]))[:2]]
    for template in templates:
        for method in ("random","cma"):
            for seed in (41,97):
                xs={tuple(a["policy"][1]) for a in h if (a["policy"][0],a["method"],a["seed"])==(template,method,seed)}
                if len(xs)!=96:raise ValueError("proposal count or duplicate")
    if len(h)!=768 or [a["policy"] for a in v]!=FIXED+best_by_arm(h,screen[0]):raise ValueError("proposal history")
    winner=select(v)["policy"]
    if data["winner"]!=winner or hashlib.sha256(json.dumps(winner).encode()).hexdigest()!=data["frozen_sha256"] or [r["policy"] for r in t]!=[DIRECT,winner]:
        raise ValueError("selection mismatch")
    print(len(h),"proposals. Frozen policy",winner,"validation",rank(select(v),v[0]),"test",rank(t[1],t[0]))
    for arm in sorted({r["arm"] for r in data["days"]}):
        rows=[r for r in data["days"] if r["arm"]==arm]
        print(arm,"sum cost",sum(r["cost"] for r in rows),"changed",sum(r["changed"] for r in rows))
if __name__=="__main__":
    parser=argparse.ArgumentParser()
    parser.add_argument("path",type=Path)
    parser.add_argument("--run",action="store_true")
    args=parser.parse_args()
    if args.run:args.path.write_text(json.dumps(run(),allow_nan=False))
    replay(json.loads(args.path.read_text()))
