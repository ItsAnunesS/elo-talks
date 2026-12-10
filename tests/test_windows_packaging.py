import hashlib
import importlib.util
import pathlib
import tempfile
import unittest
import uuid
import xml.etree.ElementTree as ET
import zipfile
from unittest.mock import patch

ROOT = pathlib.Path(__file__).resolve().parents[1]


def load(name, filename):
    spec = importlib.util.spec_from_file_location(name, ROOT / "scripts" / filename)
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


installer = load("windows_installer", "windows_installer.py")
checksums = load("combined_checksums", "combine-release-checksums.py")
dependencies = load("windows_dependencies", "prepare-windows-dependencies.py")


class WindowsPackagingTests(unittest.TestCase):
    def test_dependency_cache_rejects_sources_from_previous_pins(self):
        with tempfile.TemporaryDirectory() as temporary:
            root = pathlib.Path(temporary)
            archive = root / "input.zip"
            with zipfile.ZipFile(archive, "w") as source:
                source.writestr("include/version.h", "synthetic dependency")
            digest = hashlib.sha256(archive.read_bytes()).hexdigest()
            destination = root / "extracted"
            with (
                patch.object(dependencies, "BASE", root),
                patch.dict(dependencies.INPUTS, {"input.zip": ("unused", digest)}),
                patch.object(dependencies, "fetch", return_value=archive) as fetch,
            ):
                dependencies.unpack("input.zip", destination)
                self.assertEqual(
                    (destination / "include/version.h").read_text(),
                    "synthetic dependency",
                )
                dependencies.unpack("input.zip", destination)
                fetch.assert_called_once()
                dependencies.INPUTS["input.zip"] = ("unused", "0" * 64)
                with self.assertRaisesRegex(
                    RuntimeError, "Unrecognized dependency cache"
                ):
                    dependencies.unpack("input.zip", destination)
                (destination / ".elo-input-sha256").unlink()
                with self.assertRaisesRegex(
                    RuntimeError, "Unrecognized dependency cache"
                ):
                    dependencies.unpack("input.zip", destination)

    def setUp(self):
        self.temporary = tempfile.TemporaryDirectory()
        self.addCleanup(self.temporary.cleanup)
        self.root = pathlib.Path(self.temporary.name)
        self.bundle = self.root / "app"
        self.bundle.mkdir()
        for name in [
            "elo-talks.exe",
            "elo-talks.dll",
            "libcef.dll",
            "chrome_elf.dll",
            "icudtl.dat",
            "resources.pak",
            "vk_swiftshader.dll",
            "vk_swiftshader_icd.json",
            "elo-updater.exe",
            "elo-vault-host.exe",
            "elo-vault-control.exe",
            "dokan2.dll",
            "vcruntime140.dll",
            "vcruntime140_1.dll",
            "msvcp140.dll",
            "app.ico",
        ]:
            (self.bundle / name).write_bytes(b"synthetic build input")
        self.driver = self.root / "Dokan_x64.msi"
        self.driver.write_bytes(b"synthetic driver")
        (self.bundle / "prerequisites").mkdir()
        (self.bundle / "prerequisites/Dokan_x64.msi").write_bytes(
            self.driver.read_bytes()
        )
        self.output = self.root / "installers"

    def generate(self, version):
        installer.generate(self.bundle, self.output, self.driver, version)
        return ET.parse(self.output / "Package.wxs")

    def test_installer_and_notifications_share_the_application_identity_and_icon(self):
        package = self.generate("0.5.42")
        ns = "{" + installer.WIX + "}"
        icon = package.find(".//" + ns + "Icon")
        self.assertEqual(icon.attrib["SourceFile"], str(self.bundle / "app.ico"))
        self.assertEqual(
            package.find(f".//{ns}Property[@Id='ARPPRODUCTICON']").attrib["Value"],
            icon.attrib["Id"],
        )
        identity = package.find(
            f".//{ns}ShortcutProperty[@Key='System.AppUserModel.ID']"
        )
        self.assertEqual(identity.attrib["Value"], "dev.anuness.elotalks")
        registration = {
            value.attrib["Name"]: value.attrib["Value"]
            for value in package.findall(".//" + ns + "RegistryValue")
            if value.attrib["Key"]
            == "Software\\Classes\\AppUserModelId\\" + identity.attrib["Value"]
            and value.attrib["Root"] == "HKCU"
        }
        self.assertEqual(
            registration,
            {"DisplayName": "Elo Talks", "IconUri": "[INSTALLFOLDER]app.ico"},
        )
        bundle = ET.parse(self.output / "Bundle.wxs").find(ns + "Bundle")
        self.assertEqual(bundle.attrib["IconSourceFile"], icon.attrib["SourceFile"])

    def test_complete_bundle_and_component_identity_survive_upgrades(self):
        ns = "{" + installer.WIX + "}"
        package = self.generate("0.5.41")
        product = package.find(ns + "Package")
        self.assertEqual(product.attrib["Scope"], "perUser")
        components = {
            item.attrib["Id"]: item.attrib["Guid"]
            for item in package.findall(".//" + ns + "Component")
            if item.find(ns + "File") is not None
        }
        self.assertEqual(len(components), 17)
        self.assertEqual(len(set(components.values())), 17)
        for guid in components.values():
            self.assertEqual(uuid.UUID(guid).version, 5)
        upgraded = self.generate("0.5.42")
        self.assertEqual(
            components,
            {
                item.attrib["Id"]: item.attrib["Guid"]
                for item in upgraded.findall(".//" + ns + "Component")
                if item.find(ns + "File") is not None
            },
        )
        self.assertNotEqual(
            product.attrib["ProductCode"],
            upgraded.find(ns + "Package").attrib["ProductCode"],
        )
        self.assertEqual(
            product.attrib["UpgradeCode"],
            upgraded.find(ns + "Package").attrib["UpgradeCode"],
        )
        bundle = ET.parse(self.output / "Bundle.wxs")
        chain = bundle.findall(".//" + ns + "MsiPackage")
        self.assertEqual(len(chain), 2)
        self.assertEqual(chain[0].attrib["Permanent"], "yes")
        self.assertEqual(chain[0].attrib["SourceFile"], str(self.driver.resolve()))
        self.assertEqual(
            chain[1].attrib["SourceFile"],
            str(self.output.resolve() / "Elo.Talks_0.5.42_x64.msi"),
        )

    def test_both_installers_have_own_branding_and_offline_driver(self):
        package = self.generate("0.5.42")
        ns = "{" + installer.WIX + "}"
        self.assertIsNone(package.find(".//" + ns + "Launch"))
        self.assertIsNotNone(package.find(".//{" + installer.UI + "}WixUI"))
        payloads = [
            item.attrib["Source"] for item in package.findall(".//" + ns + "File")
        ]
        self.assertIn(str(self.bundle / "prerequisites/Dokan_x64.msi"), payloads)
        license_text = (self.output / "branding/license.rtf").read_text()
        self.assertIn("MIT License", license_text)
        self.assertIn("Permission is hereby granted", license_text)
        bundle = ET.parse(self.output / "Bundle.wxs")
        theme = bundle.find(
            ".//{" + installer.BAL + "}WixStandardBootstrapperApplication"
        )
        self.assertEqual(
            theme.attrib["LogoFile"], str(self.output / "branding/logo.png")
        )
        self.assertEqual(
            theme.attrib["LicenseFile"], str(self.output / "branding/license.rtf")
        )
        (self.bundle / "prerequisites/Dokan_x64.msi").write_bytes(b"different driver")
        with self.assertRaisesRegex(ValueError, "prerequisites must match"):
            self.generate("0.5.42")

    def test_driver_preparation_pin_matches_the_build_input(self):
        source = (ROOT / "src-tauri/src/windows/prerequisites.rs").read_text()
        self.assertIn(dependencies.INPUTS["Dokan_x64.msi"][1], source)

    def test_missing_runtime_or_driver_and_invalid_versions_are_rejected(self):
        for version in ["0.5", "1.2.3;exit", "256.0.0", "1.0.65536"]:
            with self.assertRaises(ValueError):
                self.generate(version)
        (self.bundle / "chrome_elf.dll").unlink()
        with self.assertRaises(ValueError):
            self.generate("0.5.41")

    def test_publication_requires_unchanged_producer_files_and_both_windows_formats(
        self,
    ):
        directory = self.root / "release"
        directory.mkdir()
        image = directory / "Elo.Talks_0.5.41_amd64.AppImage"
        image.write_bytes(b"verified Linux artifact")
        original = hashlib.sha256(image.read_bytes()).hexdigest()
        manifest = directory / "SHA256SUMS"
        manifest.write_text(f"{original}  {image.name}\n")
        with self.assertRaises(ValueError):
            checksums.combine(directory)
        for name in ["Elo.Talks_0.5.41_x64.msi", "Elo.Talks_0.5.41_x64-setup.exe"]:
            (directory / name).write_bytes(b"synthetic Windows artifact")
        image.write_bytes(b"tampered")
        with self.assertRaises(ValueError):
            checksums.combine(directory)
        image.write_bytes(b"verified Linux artifact")
        checksums.combine(directory)
        self.assertEqual(len(manifest.read_text().splitlines()), 3)
        self.assertIn(f"{original}  {image.name}", manifest.read_text())
