#!/usr/bin/env python3
import argparse
import json
import math
from pathlib import Path

from PIL import Image, ImageChops, ImageStat

parser = argparse.ArgumentParser()
parser.add_argument("expected")
parser.add_argument("actual")
parser.add_argument("--diff", required=True)
parser.add_argument("--report", required=True)
args = parser.parse_args()

expected = Image.open(args.expected).convert("RGBA")
actual = Image.open(args.actual).convert("RGBA")
if expected.size != actual.size:
    parser.error(f"Image sizes differ: {expected.size} vs {actual.size}")

difference = ImageChops.difference(expected, actual)
channels = difference.split()
Image.merge("RGB", tuple(
    ImageChops.lighter(channel, channels[3]) for channel in channels[:3]
)).save(args.diff)

pixel_count = expected.width * expected.height
changed = sum(pixel != (0, 0, 0, 0) for pixel in difference.getdata())
rms = ImageStat.Stat(difference).rms
report = {
    "size": list(expected.size),
    "changed_pixel_fraction": changed / pixel_count,
    "normalized_rmse": math.sqrt(sum(value * value for value in rms) / 4) / 255,
    "ssim": None,
    "note": "Exact RGBA diff; SSIM optional and diagnostic only.",
}
try:
    import numpy as np
    from skimage.metrics import structural_similarity
    if min(expected.size) >= 7:
        report["ssim"] = float(structural_similarity(
            np.asarray(expected), np.asarray(actual), channel_axis=2, data_range=255
        ))
except ImportError:
    pass

Path(args.report).write_text(json.dumps(report, indent=2) + "\n")
print(json.dumps(report, indent=2))
