"""从正式发布的未签名 IPA 生成 AltStore Classic / SideStore 共用的软件源。"""

import hashlib
import json
import plistlib
import re
import sys
import zipfile
from pathlib import Path

BUNDLE = "io.github.kakacat.kilikili"


def generate(ipa, release, repo, previous=None):
    with zipfile.ZipFile(ipa) as archive:
        info = plistlib.loads(archive.read("Payload/KiliKili.app/Info.plist"))
    version = info["CFBundleShortVersionString"]
    tag = release["tag_name"]
    if info["CFBundleIdentifier"] != BUNDLE or release["draft"] or release["prerelease"]:
        raise ValueError("软件源仅接受正式版 KiliKili")
    if not re.fullmatch(r"\d+\.\d+\.\d+", version) or tag not in (version, "v" + version):
        raise ValueError(f"发布标签 {tag} 与安装包版本 {version} 不匹配")
    if previous:
        old = previous["apps"][0]["versions"][0]["version"]
        if tuple(map(int, old.split("."))) > tuple(map(int, version.split("."))):
            raise ValueError(f"拒绝将软件源从 {old} 回退到 {version}")

    asset, = [a for a in release["assets"] if a["name"] == "KiliKili.ipa"]
    with ipa.open("rb") as f:
        digest = hashlib.file_digest(f, "sha256").hexdigest()
    if (asset["state"] != "uploaded" or asset["size"] != ipa.stat().st_size
            or asset["digest"] != "sha256:" + digest):
        raise ValueError("发布资产与构建产物不一致")

    raw = f"https://raw.githubusercontent.com/{repo}/main"
    icon = f"{raw}/app-slint/ios/Assets.xcassets/AppIcon.appiconset/Icon-App-1024x1024@1x.png"
    privacy = {k: v for k, v in info.items() if k.endswith("UsageDescription")}
    return {
        "name": "KiliKili",
        "identifier": BUNDLE + ".source",
        "sourceURL": f"https://raw.githubusercontent.com/{repo}/altsource/apps.json",
        "website": f"https://github.com/{repo}",
        "iconURL": icon,
        "apps": [{
            "name": "KiliKili",
            "bundleIdentifier": BUNDLE,
            "developerName": "kakacat",
            "localizedDescription": "开源哔哩哔哩第三方客户端，支持 iPhone 和 iPad。",
            "iconURL": icon,
            "screenshotURLs": [f"{raw}/assets/screenshots/kilikili-ios-{page}.png"
                               for page in ("home", "video")],
            "appPermissions": {"entitlements": [], "privacy": privacy},
            "versions": [{
                "version": version,
                "date": release["published_at"],
                "localizedDescription": release.get("body") or release["html_url"],
                "downloadURL": asset["browser_download_url"],
                "size": asset["size"],
                "minOSVersion": info["MinimumOSVersion"],
            }],
        }],
        "news": [],
    }


if __name__ == "__main__":
    ipa, metadata, repo, output = sys.argv[1:]
    path = Path(output)
    previous = json.loads(path.read_bytes()) if path.exists() else None
    source = generate(Path(ipa), json.loads(Path(metadata).read_bytes()), repo, previous)
    path.write_text(json.dumps(source, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")
