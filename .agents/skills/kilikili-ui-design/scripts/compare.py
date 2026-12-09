#!/usr/bin/env python3
import argparse,json,math
from pathlib import Path
from PIL import Image, ImageChops, ImageStat
p=argparse.ArgumentParser(); p.add_argument("expected"); p.add_argument("actual"); p.add_argument("--diff",required=True); p.add_argument("--report",required=True); a=p.parse_args()
x=Image.open(a.expected).convert("RGBA"); y=Image.open(a.actual).convert("RGBA")
if x.size!=y.size: p.error(f"Image sizes differ: {x.size} vs {y.size}")
d=ImageChops.difference(x,y); channels=d.split(); Image.merge("RGB",tuple(ImageChops.lighter(c,channels[3]) for c in channels[:3])).save(a.diff)
n=x.width*x.height; changed=sum(v!=(0,0,0,0) for v in d.getdata()); rms=ImageStat.Stat(d).rms
r={"size":list(x.size),"changed_pixel_fraction":changed/n,"normalized_rmse":math.sqrt(sum(v*v for v in rms)/4)/255,"ssim":None,"note":"Exact RGBA diff; SSIM optional and diagnostic only."}
try:
 import numpy as np
 from skimage.metrics import structural_similarity
 if min(x.size)>=7:r["ssim"]=float(structural_similarity(np.asarray(x),np.asarray(y),channel_axis=2,data_range=255))
except ImportError:pass
Path(a.report).write_text(json.dumps(r,indent=2)+"\\n"); print(json.dumps(r))
