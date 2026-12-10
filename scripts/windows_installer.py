"""Deterministic per-user MSI plus EXE bootstrapper for Elo Talks Windows x64."""

import argparse
import hashlib
from pathlib import Path
import re
import uuid
import xml.etree.ElementTree as ET

WIX = "http://wixtoolset.org/schemas/v4/wxs"
BAL = WIX + "/bal"
UI = WIX + "/ui"
UPGRADE_CODE = "8396E30D-593C-46CA-9F6A-B9F188787F59"
BUNDLE_CODE = "EF7239D8-8A62-4A3F-80C0-672893418489"
ET.register_namespace("", WIX)
ET.register_namespace("bal", BAL)
ET.register_namespace("ui", UI)


def element(parent, name, **attributes):
    return ET.SubElement(parent, "{" + WIX + "}" + name, attributes)


def identifier(prefix, path):
    return prefix + hashlib.sha256(path.encode()).hexdigest()[:24]


def generate(bundle, output, driver, version):
    if not re.fullmatch(r"\d+\.\d+\.\d+", version):
        raise ValueError("Invalid installer version")
    major, minor, patch = map(int, version.split("."))
    if major > 255 or minor > 255 or patch > 65535:
        raise ValueError("Version exceeds MSI limits")
    bundle, output, driver = bundle.resolve(), output.resolve(), driver.resolve()
    required = [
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
        "prerequisites/Dokan_x64.msi",
    ]
    if any(not (bundle / name).is_file() for name in required) or not driver.is_file():
        raise ValueError("Incomplete Windows application bundle or Dokany prerequisite")
    entries = list(bundle.rglob("*"))
    if any(
        path.is_symlink() or not path.resolve().is_relative_to(bundle)
        for path in entries
    ):
        raise ValueError("Linked or external paths cannot be packaged")
    with driver.open("rb") as source, (bundle / "prerequisites/Dokan_x64.msi").open(
        "rb"
    ) as embedded:
        if (
            hashlib.file_digest(source, "sha256").digest()
            != hashlib.file_digest(embedded, "sha256").digest()
        ):
            raise ValueError("Bundled and EXE filesystem prerequisites must match")
    files = sorted(
        path for path in entries if path.is_file() and path.suffix.lower() != ".pdb"
    )
    root = ET.Element("{" + WIX + "}Wix")
    package = element(
        root,
        "Package",
        Name="Elo Talks",
        Manufacturer="AnunesS",
        Version=version,
        Language="1033",
        Scope="perUser",
        UpgradeCode=UPGRADE_CODE,
        ProductCode=str(uuid.uuid5(uuid.UUID(UPGRADE_CODE), version)),
    )
    element(
        package,
        "MajorUpgrade",
        DowngradeErrorMessage="A newer version of Elo Talks is already installed.",
    )
    element(package, "MediaTemplate", EmbedCab="yes")
    element(package, "Icon", Id="AppIcon", SourceFile=str(bundle / "app.ico"))
    element(package, "Property", Id="ARPPRODUCTICON", Value="AppIcon")
    ET.SubElement(package, "{" + UI + "}WixUI", {"Id": "WixUI_Minimal"})
    for name, filename in {
        "WixUIDialogBmp": "dialog.png",
        "WixUIBannerBmp": "banner.png",
        "WixUILicenseRtf": "license.rtf",
    }.items():
        element(
            package, "WixVariable", Id=name, Value=str(output / "branding" / filename)
        )
    local = element(package, "StandardDirectory", Id="LocalAppDataFolder")
    programs = element(local, "Directory", Id="UserPrograms", Name="Programs")
    install = element(programs, "Directory", Id="INSTALLFOLDER", Name="Elo Talks")
    directories = {".": install}
    feature = element(package, "Feature", Id="App", Title="Elo Talks", Level="1")
    for path in files:
        relative = path.relative_to(bundle)
        folder = relative.parent
        for ancestor in reversed([folder, *folder.parents]):
            key = ancestor.as_posix()
            if key == "." or key in directories:
                continue
            directories[key] = element(
                directories[ancestor.parent.as_posix()],
                "Directory",
                Id=identifier("D", key),
                Name=ancestor.name,
            )
        component_id = identifier("C", relative.as_posix())
        component_guid = str(
            uuid.uuid5(uuid.UUID(UPGRADE_CODE), "component/" + relative.as_posix())
        )
        component = element(
            directories[folder.as_posix()],
            "Component",
            Id=component_id,
            Guid=component_guid,
            Bitness="always64",
        )
        element(
            component, "File", Id=identifier("F", relative.as_posix()), Source=str(path)
        )
        element(
            component,
            "RegistryValue",
            Root="HKCU",
            Key="Software\\AnunesS\\EloTalks\\Installer",
            Name=component_id,
            Type="integer",
            Value="1",
            KeyPath="yes",
        )
        element(feature, "ComponentRef", Id=component_id)
    menu = element(package, "StandardDirectory", Id="ProgramMenuFolder")
    menu = element(menu, "Directory", Id="MenuFolder", Name="Elo Talks")
    component = element(menu, "Component", Id="Shortcut", Guid="*")
    shortcut = element(
        component,
        "Shortcut",
        Id="StartMenu",
        Name="Elo Talks",
        Target="[INSTALLFOLDER]elo-talks.exe",
        WorkingDirectory="INSTALLFOLDER",
        Icon="AppIcon",
    )
    element(
        shortcut,
        "ShortcutProperty",
        Key="System.AppUserModel.ID",
        Value="dev.anuness.elotalks",
    )
    # Windows resolves notification branding through the same explicit identity.
    for name, value in {
        "DisplayName": "Elo Talks",
        "IconUri": "[INSTALLFOLDER]app.ico",
    }.items():
        element(
            component,
            "RegistryValue",
            Root="HKCU",
            Key="Software\\Classes\\AppUserModelId\\dev.anuness.elotalks",
            Name=name,
            Type="expandable",
            Value=value,
        )
    element(component, "RemoveFolder", Id="RemoveMenu", On="uninstall")
    for directory_id in [
        "INSTALLFOLDER",
        *[identifier("D", name) for name in directories if name != "."],
    ]:
        element(
            component,
            "RemoveFolder",
            Id="R" + directory_id,
            Directory=directory_id,
            On="uninstall",
        )
    element(
        component,
        "RegistryValue",
        Root="HKCU",
        Key="Software\\AnunesS\\EloTalks\\Installer",
        Name="Shortcut",
        Type="integer",
        Value="1",
        KeyPath="yes",
    )
    element(feature, "ComponentRef", Id="Shortcut")
    branding = output / "branding"
    branding.mkdir(parents=True, exist_ok=True)
    license_text = (Path(__file__).resolve().parents[1] / "LICENSE").read_text(
        encoding="utf-8"
    )
    escaped = license_text.replace("\\", "\\\\").replace("{", "\\{").replace("}", "\\}")
    (branding / "license.rtf").write_text(
        "{\\rtf1\\ansi\\deff0{\\fonttbl{\\f0 Segoe UI;}}\\f0\\fs18 "
        + escaped.replace("\n", "\\par\n")
        + "}",
        encoding="utf-8",
    )
    ET.indent(root)
    ET.ElementTree(root).write(
        output / "Package.wxs", encoding="utf-8", xml_declaration=True
    )
    root = ET.Element("{" + WIX + "}Wix")
    bundle_element = element(
        root,
        "Bundle",
        Name="Elo Talks",
        Manufacturer="AnunesS",
        Version=version,
        UpgradeCode=BUNDLE_CODE,
        IconSourceFile=str(bundle / "app.ico"),
    )
    bootstrapper = element(bundle_element, "BootstrapperApplication")
    ET.SubElement(
        bootstrapper,
        "{" + BAL + "}WixStandardBootstrapperApplication",
        {
            "Theme": "rtfLargeLicense",
            "ShowVersion": "yes",
            "LicenseFile": str(output / "branding/license.rtf"),
            "LogoFile": str(output / "branding/logo.png"),
        },
    )
    chain = element(bundle_element, "Chain")
    element(
        chain,
        "MsiPackage",
        SourceFile=str(driver),
        Visible="no",
        Vital="yes",
        Permanent="yes",
    )
    element(
        chain,
        "MsiPackage",
        SourceFile=str(output / f"Elo.Talks_{version}_x64.msi"),
        Visible="no",
        Vital="yes",
    )
    ET.indent(root)
    ET.ElementTree(root).write(
        output / "Bundle.wxs", encoding="utf-8", xml_declaration=True
    )


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("--bundle", type=Path, required=True)
    parser.add_argument("--output", type=Path, required=True)
    parser.add_argument("--driver", type=Path, required=True)
    parser.add_argument("--version", required=True)
    args = parser.parse_args()
    generate(args.bundle, args.output, args.driver, args.version)
