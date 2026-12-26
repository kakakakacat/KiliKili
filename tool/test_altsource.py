import hashlib
import plistlib
import tempfile
import unittest
import zipfile
from pathlib import Path

from altsource import BUNDLE, generate


class SourceTest(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.ipa = Path(tmp.name) / "KiliKili.ipa"
        self.release = dict(tag_name="v0.3.1", draft=False, prerelease=False,
                            published_at="2026-01-01T00:00:00Z", html_url="https://example.org")
        self.package(BUNDLE)

    def package(self, bundle):
        info = dict(CFBundleIdentifier=bundle, CFBundleShortVersionString="0.3.1",
                    MinimumOSVersion="16.0", NSLocalNetworkUsageDescription="投屏")
        with zipfile.ZipFile(self.ipa, "w") as archive:
            archive.writestr("Payload/KiliKili.app/Info.plist",
                             plistlib.dumps(info, fmt=plistlib.FMT_BINARY))
        self.release["assets"] = [dict(
            name=self.ipa.name, size=self.ipa.stat().st_size, state="uploaded",
            digest="sha256:" + hashlib.sha256(self.ipa.read_bytes()).hexdigest(),
            browser_download_url="https://example.org/KiliKili.ipa")]

    def source(self, previous=None):
        return generate(self.ipa, self.release, "owner/repo", previous)

    def test_metadata_and_retry(self):
        source = self.source()
        self.assertEqual(self.source(source), source)
        app = source["apps"][0]
        self.assertEqual(app["appPermissions"]["privacy"], {"NSLocalNetworkUsageDescription": "投屏"})
        version = app["versions"][0]
        self.assertEqual(version["version"], "0.3.1")
        self.assertEqual(version["minOSVersion"], "16.0")
        self.assertEqual(version["size"], self.ipa.stat().st_size)
        self.assertEqual(version["downloadURL"], "https://example.org/KiliKili.ipa")
        self.assertNotIn("buildVersion", version)

    def test_validation_package(self):
        self.package(BUNDLE + ".slint")
        with self.assertRaises(ValueError):
            self.source()

    def test_invalid_release(self):
        for key, value in [("draft", True), ("prerelease", True), ("tag_name", "v0.3.2")]:
            with self.subTest(key=key), self.assertRaises(ValueError):
                generate(self.ipa, {**self.release, key: value}, "owner/repo")

    def test_wrong_digest(self):
        self.release["assets"][0]["digest"] = "sha256:bad"
        with self.assertRaises(ValueError):
            self.source()

    def test_rollback(self):
        previous = self.source()
        previous["apps"][0]["versions"][0]["version"] = "0.10.0"
        with self.assertRaises(ValueError):
            self.source(previous)
