#!/usr/bin/env python3
"""AARI-RDP-01: real-trace CPU/RAM forecasting baseline and compact C export."""
from __future__ import annotations
import argparse, csv, gzip, hashlib, json, math, platform, resource, subprocess, sys
from pathlib import Path
import numpy as np
from sklearn.tree import DecisionTreeRegressor

SOURCE_URL = "https://commondatastorage.googleapis.com/clusterdata-2011-2/task_usage/part-00000-of-00500.csv.gz"
SOURCE_DOC = "https://github.com/google/cluster-data/blob/master/ClusterData2011_2.md"
LICENSE = "CC-BY-4.0"
LICENSE_URL = "https://creativecommons.org/licenses/by/4.0/"
FEATURES = ["cpu_t_minus_2","cpu_t_minus_1","memory_t_minus_2_pages","memory_t_minus_1_pages","cpu_delta","memory_delta_pages","duration_t_minus_2_seconds","duration_t_minus_1_seconds","sampling_rate_t_minus_1"]
TARGETS = ["cpu_next_core_seconds_per_second","memory_next_canonical_pages"]
MAX_FIELDS = 19
MAX_GAP_S = 90.0
MAX_DURATION_S = 420.0

def parse_row(row):
    if len(row) < MAX_FIELDS:
        return None
    try:
        start, end = int(row[0]), int(row[1])
        job, task, machine = row[2], row[3], row[4]
        cpu, mem = float(row[5]), float(row[6])
        sample_rate = float(row[17]) if row[17] else 1.0
    except (ValueError, IndexError, OverflowError):
        return None
    duration = (end-start)/1_000_000.0
    if not job or not task or not math.isfinite(cpu) or not math.isfinite(mem):
        return None
    if cpu < 0 or mem < 0 or duration <= 0 or duration > MAX_DURATION_S:
        return None
    if not math.isfinite(sample_rate) or sample_rate <= 0:
        sample_rate = 1.0
    return {"start":start,"end":end,"job":job,"task":task,"machine":machine,
            "cpu":cpu,"mem":mem,"duration":duration,"rate":min(sample_rate,300.0)}

def adjacent(a,b):
    gap=(b["start"]-a["end"])/1_000_000.0
    return -2.0 <= gap <= MAX_GAP_S

def bucket(key):
    return int(hashlib.sha256("|".join(key).encode()).hexdigest()[:8],16)%100

def build_samples(path,max_rows,max_samples):
    previous={}
    xs,ys,groups=[],[],[]
    stats={"raw_rows_seen":0,"invalid_rows":0,"valid_rows":0,"contiguous_pairs":0}
    op=gzip.open if path.suffix==".gz" else open
    with op(path,"rt",encoding="utf-8",newline="") as f:
        for row in csv.reader(f):
            stats["raw_rows_seen"]+=1
            if stats["raw_rows_seen"]>max_rows: break
            cur=parse_row(row)
            if cur is None:
                stats["invalid_rows"]+=1
                continue
            stats["valid_rows"]+=1
            key=(cur["job"],cur["task"],cur["machine"])
            seq=previous.get(key,[])
            if len(seq)==2 and adjacent(seq[0],seq[1]) and adjacent(seq[1],cur):
                old,last=seq
                xs.append([old["cpu"],last["cpu"],old["mem"],last["mem"],
                           last["cpu"]-old["cpu"],last["mem"]-old["mem"],
                           old["duration"],last["duration"],last["rate"]])
                ys.append([cur["cpu"],cur["mem"]])
                groups.append(bucket(key))
                stats["contiguous_pairs"]+=1
                if len(xs)>=max_samples: break
            if seq and adjacent(seq[-1],cur):
                previous[key]=[seq[-1],cur]
            else:
                previous[key]=[cur]
    stats["samples_kept"]=len(xs)
    if not xs: raise RuntimeError("No valid consecutive task usage rows; inspect source shard/schema.")
    return np.asarray(xs,float),np.asarray(ys,float),np.asarray(groups,int),stats

def scores(y,p):
    out={}
    for i,name in enumerate(TARGETS):
        e=p[:,i]-y[:,i]
        out[name]={"mae":float(np.mean(np.abs(e))),"rmse":float(np.sqrt(np.mean(e*e))),"n":len(y)}
    return out

def write_c_export(model,x,out):
    t=model.tree_
    arr=lambda xs:", ".join(str(int(v)) for v in xs)
    flt=lambda xs:", ".join(format(float(v),".17g") for v in xs)
    header="""#ifndef AARI_RDP01_MODEL_H
#define AARI_RDP01_MODEL_H
#define AARI_RDP01_FEATURES %d
#define AARI_RDP01_NODES %d
static const int aari_left[AARI_RDP01_NODES]={%s};
static const int aari_right[AARI_RDP01_NODES]={%s};
static const int aari_feature[AARI_RDP01_NODES]={%s};
static const double aari_threshold[AARI_RDP01_NODES]={%s};
static const double aari_cpu[AARI_RDP01_NODES]={%s};
static const double aari_mem[AARI_RDP01_NODES]={%s};
static inline void aari_rdp01_predict(const double *x,double *cpu,double *mem){
 int n=0,steps=0;
 while(aari_left[n]>=0 && aari_right[n]>=0 && steps++<AARI_RDP01_NODES){
  int f=aari_feature[n]; n=(x[f]<=aari_threshold[n])?aari_left[n]:aari_right[n];
  if(n<0 || n>=AARI_RDP01_NODES){*cpu=0;*mem=0;return;}
 }
 *cpu=aari_cpu[n]; *mem=aari_mem[n];
}
#endif
"""%(len(FEATURES),t.node_count,arr(t.children_left),arr(t.children_right),arr(t.feature),
     flt(t.threshold),flt(t.value[:,0,0]),flt(t.value[:,0,1]))
    hp=out/"aari_rdp01_model.h"; hp.write_text(header)
    vec=", ".join(format(float(v),".17g") for v in x)
    cp=out/"aari_rdp01_smoke.c"
    cp.write_text('#include <stdio.h>\n#include "aari_rdp01_model.h"\nint main(void){\n'
      f' double x[AARI_RDP01_FEATURES]={{{vec}}}; double c=0,m=0; aari_rdp01_predict(x,&c,&m); printf("%.17g,%.17g\\\\n",c,m); return 0; }}\n')
    exe=out/"aari_rdp01_smoke"
    comp=subprocess.run(["gcc","-std=c11","-O2","-Wall","-Wextra","-Werror",str(cp),"-o",str(exe)],capture_output=True,text=True)
    if comp.returncode: raise RuntimeError("C export compilation failed: "+comp.stderr[-2000:])
    run=subprocess.run([str(exe)],capture_output=True,text=True)
    if run.returncode: raise RuntimeError("C smoke execution failed: "+run.stderr[-2000:])
    vals=[float(z) for z in run.stdout.strip().split(",")]
    py=model.predict(np.asarray([x]))[0]
    diff=float(np.max(np.abs(np.asarray(vals)-py)))
    if diff>1e-9: raise RuntimeError("C/Python parity failure: "+str(diff))
    return {"status":"PASS","max_abs_difference":diff,"header_bytes":hp.stat().st_size,"binary_bytes":exe.stat().st_size}

def main():
    p=argparse.ArgumentParser()
    p.add_argument("--input",type=Path)
    p.add_argument("--output-dir",type=Path,required=True)
    p.add_argument("--max-raw-rows",type=int,default=1500000)
    p.add_argument("--max-examples",type=int,default=50000)
    p.add_argument("--self-test",action="store_true")
    a=p.parse_args(); a.output_dir.mkdir(parents=True,exist_ok=True)

    if a.self_test:
        rng=np.random.default_rng(41)
        x=rng.uniform(0,1,(600,len(FEATURES)))
        y=np.column_stack([.7*x[:,1]+.15*x[:,0]+.1*x[:,4],.65*x[:,3]+.2*x[:,2]+.05*x[:,5]])
        g=np.arange(len(x))%100
        stats={"synthetic_only":True,"samples_kept":len(x)}
    else:
        if not a.input or not a.input.exists(): p.error("--input must exist")
        x,y,g,stats=build_samples(a.input,a.max_raw_rows,a.max_examples)

    tr=g<70; va=(g>=70)&(g<85); te=g>=85
    if tr.sum()<100 or te.sum()<30: raise RuntimeError(f"Too few grouped samples: train={tr.sum()} val={va.sum()} test={te.sum()}")
    model=DecisionTreeRegressor(max_depth=4,min_samples_leaf=20,random_state=41)
    model.fit(x[tr],y[tr])
    pred=model.predict(x[te]); base=np.column_stack([x[te,1],x[te,3]])
    validation={}
    if va.any():
        validation={"baseline":scores(y[va],np.column_stack([x[va,1],x[va,3]])),
                    "tree":scores(y[va],model.predict(x[va]))}
    ccheck=write_c_export(model,x[te][0],a.output_dir)
    n=min(2000,len(x))
    np.savetxt(a.output_dir/"prepared_sample.csv",np.column_stack([x[:n],y[:n]]),delimiter=",",
        header=",".join(FEATURES+TARGETS),comments="",fmt="%.10g")
    try:
        digest=None
        if a.input:
            hasher=hashlib.sha256()
            with a.input.open("rb") as src:
                for chunk in iter(lambda: src.read(1024*1024), b""):
                    hasher.update(chunk)
            digest=hasher.hexdigest()
        source_bytes=a.input.stat().st_size if a.input else None
    except OSError: digest,source_bytes=None,None
    rss=resource.getrusage(resource.RUSAGE_SELF).ru_maxrss
    metrics={"model_id":"AARI-RDP-01","dataset_kind":"SYNTHETIC_SELF_TEST" if a.self_test else "REAL_PUBLIC_TRACE",
      "source_url":SOURCE_URL,"source_documentation":SOURCE_DOC,"license":LICENSE,"license_url":LICENSE_URL,
      "cpu_unit":"core-seconds per second","memory_unit":"canonical pages; retained unchanged, not converted to bytes",
      "horizon":"next contiguous task_usage observation (typically 300 seconds)",
      "features":FEATURES,"targets":TARGETS,"group_split":"SHA-256 of job/task/machine: 70/15/15 train/validation/test",
      "data_counters":stats,"split_counts":{"train":int(tr.sum()),"validation":int(va.sum()),"test":int(te.sum())},
      "validation":validation,"test":{"persistence_baseline":scores(y[te],base),"decision_tree":scores(y[te],pred)},
      "tree":{"max_depth":int(model.get_depth()),"nodes":int(model.tree_.node_count)},
      "c_export":ccheck,"source_sha256":digest,"source_bytes":source_bytes,
      "research_host":{"python":sys.version.split()[0],"numpy":np.__version__,
        "sklearn":__import__("sklearn").__version__,"platform":platform.platform(),
        "peak_rss_mb":rss/1024.0 if platform.system()!="Darwin" else rss/1048576.0,
        "note":"Training host measurement; not AARI's process RSS."}}
    (a.output_dir/"metrics.json").write_text(json.dumps(metrics,indent=2))
    manifest={"model_id":"AARI-RDP-01","model":"multi-output DecisionTreeRegressor",
      "parameters":{"max_depth":4,"min_samples_leaf":20,"random_state":41},
      "features":FEATURES,"targets":TARGETS,"source":SOURCE_URL,"source_doc":SOURCE_DOC,
      "license":LICENSE,"license_url":LICENSE_URL,
      "memory_label":"Google canonical memory pages; keep source unit",
      "runtime_budget":{"ram_max_mb":128,"rom_max_mb":200,"cpu":"maximum permitted by host/device policy","gpu":"none"},
      "dual_dsa":{"DSA-1":"data preparation, analysis, feature/model evaluation",
                  "DSA-2":"uses AARI ML demand estimates for dynamic segmentation",
                  "control":"ML guides both; OS policy enforces hard limits"},
      "warning":"Research baseline only. May not generalize from May 2011 workloads to current Alphex devices."}
    (a.output_dir/"model_manifest.json").write_text(json.dumps(manifest,indent=2))
    print(json.dumps({"status":"SYNTHETIC_PIPELINE_TESTED" if a.self_test else "REAL_DATA_MODEL_TRAINED_RESEARCH_BASELINE",
      "samples":stats["samples_kept"],"split":{"train":int(tr.sum()),"validation":int(va.sum()),"test":int(te.sum())},
      "test":{"baseline":scores(y[te],base),"tree":scores(y[te],pred)},"c_export":ccheck},indent=2))

if __name__=="__main__":
    raise SystemExit(main())
