#!/usr/bin/env python3
"""Fetch pinned Windows build inputs and isolate the filesystem helper namespace."""
import hashlib
import json
import pathlib
import shutil
import tarfile
import tempfile
import urllib.request
import zipfile

ROOT = pathlib.Path(__file__).resolve().parents[1]
BASE = ROOT / "target/windows-dependencies"
INPUTS = {
    "nasm-3.02-win64.zip": (
        "https://www.nasm.us/pub/nasm/releasebuilds/3.02/win64/nasm-3.02-win64.zip",
        "161d0bfaff53c2f9e9f3e69fd0672323ebabafd1268976a5cec11be92a19aee7",
    ),
    "cppcryptfs-src.tar.gz": (
        "https://codeload.github.com/bailey27/cppcryptfs/tar.gz/refs/tags/v1.4.5.2",
        "10b52ed604c440b4da24f376d4df4e76a7a942e03d3dbf805ea29b98bf208433",
    ),
    "rapidjson-src.tar.gz": (
        "https://codeload.github.com/Tencent/rapidjson/tar.gz/297637bc0a0f00dc504dbc1a47ebdaa577f8ae19",
        "104f57d1512da80740a3eca7d7b2acee7f749d79dbf15328ad1869c5c962011b",
    ),
    "openssl-4.1.1.tar.gz": (
        "https://github.com/openssl/openssl/releases/download/openssl-4.1.1/openssl-4.1.1.tar.gz",
        "cb6a1080edd2f71fd0cf785d57df479fe67998aa166151f407cb50e50db8fc62",
    ),
    "dokany-source.tar.gz": (
        "https://codeload.github.com/dokan-dev/dokany/tar.gz/refs/tags/v2.3.1.1000",
        "6aa9ae8a38808724bc93dfc4f9c2a5e0bd297535e9d23292db01bd448a128062",
    ),
    "dokan.zip": (
        "https://github.com/dokan-dev/dokany/releases/download/v2.3.1.1000/dokan.zip",
        "cbfb89718d4e671f8dd65187912c1141fde0e5197f40ac2979b3216753d42c7c",
    ),
    "Dokan_x64.msi": (
        "https://github.com/dokan-dev/dokany/releases/download/v2.3.1.1000/Dokan_x64.msi",
        "69ff8cb37bfec3a75921c85ffd1c6370b50a9ec4ecef2cf3a009d488dcbf5465",
    ),
}


def valid(path, digest):
    if not path.is_file():
        return False
    with path.open("rb") as source:
        return hashlib.file_digest(source, "sha256").hexdigest() == digest


def fetch(name):
    url, digest = INPUTS[name]
    cache = ROOT / "target/windows-downloads"
    cache.mkdir(parents=True, exist_ok=True)
    path = cache / name
    if not valid(path, digest):
        with tempfile.NamedTemporaryFile(dir=cache, delete=False) as output:
            temporary = pathlib.Path(output.name)
            try:
                with urllib.request.urlopen(url, timeout=120) as source:
                    shutil.copyfileobj(source, output, 1024 * 1024)
                output.flush()
                output.close()
                if not valid(temporary, digest):
                    raise RuntimeError(f"Pinned SHA-256 verification failed: {name}")
                temporary.replace(path)
            finally:
                temporary.unlink(missing_ok=True)
    return path


def unpack(name, destination):
    digest = INPUTS[name][1]
    marker = destination / ".elo-input-sha256"
    if destination.exists():
        if not marker.is_file() or marker.read_text().strip() != digest:
            raise RuntimeError(
                f"Unrecognized dependency cache: {destination}. "
                "Preserve it and retry with a clean target directory."
            )
        return destination
    archive = fetch(name)
    with tempfile.TemporaryDirectory(dir=BASE) as temporary:
        stage = pathlib.Path(temporary)
        if name.endswith(".zip"):
            with zipfile.ZipFile(archive) as source:
                for entry in source.infolist():
                    resolved = (stage / entry.filename).resolve()
                    if (
                        not resolved.is_relative_to(stage.resolve())
                        or entry.external_attr >> 16 & 0o170000 == 0o120000
                    ):
                        raise RuntimeError(
                            "Archive contains an external or linked path"
                        )
                source.extractall(stage)
            shutil.copytree(stage, destination)
        else:
            with tarfile.open(archive) as source:
                source.extractall(stage, filter="data")
            directories = list(stage.iterdir())
            if len(directories) != 1 or not directories[0].is_dir():
                raise RuntimeError("Unexpected source archive layout")
            shutil.copytree(directories[0], destination)
    marker.write_text(digest + "\n")
    return destination


def replace_once(path, old, new):
    source = path.read_text()
    if new in source:
        return
    if source.count(old) != 1:
        raise RuntimeError(f"Upstream source changed: {path.name}")
    path.write_text(source.replace(old, new))


def isolate_helper(source):
    # This file uses a legacy copyright byte; preserve its original encoding.
    folder_dialog = source / "cppcryptfs/ui/FolderDialog.cpp"
    original = folder_dialog.read_bytes()
    explicit_resource = b'#include "../resource.h"'
    if explicit_resource not in original:
        resource = b'#include "resource.h"'
        if original.count(resource) != 1:
            raise RuntimeError("Upstream folder-dialog resource include changed")
        folder_dialog.write_bytes(original.replace(resource, explicit_resource))
    replace_once(
        source / "libipc/common.h",
        r"pipe\\cppcryptfs_cmd",
        r"pipe\\dev.anuness.elotalks.vault",
    )
    common = source / "libipc/common.cpp"
    replace_once(
        source / "libipc/common.h",
        "const wchar_t* GetNamedPipeName",
        "const wchar_t* GetEloNamespace();\nconst wchar_t* GetNamedPipeName",
    )
    replace_once(
        common,
        "const wchar_t* GetNamedPipeName(bool check_env)",
        r"""const wchar_t* GetEloNamespace() {
    static wchar_t value[65]{};
    static once_flag ready;
    call_once(ready, []() {
        if (GetEnvironmentVariableW(L"ELO_VAULT_NAMESPACE", value, 65) != 64) std::abort();
        for (size_t i = 0; i < 64; ++i) if (!((value[i] >= L'0' && value[i] <= L'9') || (value[i] >= L'a' && value[i] <= L'f'))) std::abort();
    });
    return value;
}
const wchar_t* GetNamedPipeName(bool check_env)""",
    )
    replace_once(
        common,
        'pipe_name = CMD_NAMED_PIPE_BASE + wstring(L"_") + session_decoration;',
        'pipe_name = CMD_NAMED_PIPE_BASE + wstring(L"_") + GetEloNamespace() + L"_" + session_decoration;',
    )
    app = source / "cppcryptfs/cppcryptfs.cpp"
    replace_once(
        app,
        '#include "../libipc/client.h"',
        '#include "../libipc/client.h"\n#include "../libipc/common.h"',
    )
    replace_once(
        app,
        'const WCHAR *szUniqueNamedMutex = L"cppcryptfs-A7DDB0CF-A856-4E8A-A4E9-722473FB5E49";',
        'wstring elo_mutex = wstring(L"Local\\\\dev.anuness.elotalks.vault.") + GetEloNamespace();\n    const WCHAR *szUniqueNamedMutex = elo_mutex.c_str();',
    )
    replace_once(
        app,
        'SetRegistryKey(_T("cppcryptfs"))',
        'SetRegistryKey((wstring(L"AnunesS\\\\EloTalksVault\\\\") + GetEloNamespace()).c_str())',
    )
    replace_once(
        app,
        '\tm_system_tray_icon = make_shared<CMenuTrayIcon>(L"cppcryptfs", m_hIcon, IDR_PopUps, ID_IDR_SHOWCPPCRYPTFS);',
        "    // The owning Elo Talks process provides the only tray menu.",
    )
    controls = source / "cppcryptfs/ui/uiutil.cpp"
    replace_once(
        controls,
        '\tif (force)\n\t\treturn L"";',
        '\tif (force)\n\t\treturn L"Forced unmount is disabled for Elo Talks.";',
    )
    replace_once(
        controls,
        '\tbool warn = false;\n\tCryptSettings::getInstance().GetSettingCurrent(WARN_IF_IN_USE_ON_DISMOUNT, warn);\n\n\tif (!warn) {\n\t\treturn L"";\n\t}\n',
        "    // Closure must always reject outstanding handles, independent of UI preferences.\n",
    )
    certificate = source / "libipc/certutil.cpp"
    replace_once(
        certificate,
        "OpenProcess(PROCESS_QUERY_INFORMATION | PROCESS_VM_READ, FALSE, processId)",
        "OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, FALSE, processId)",
    )
    replace_once(
        certificate,
        "if (GetModuleFileNameEx(processHandle, NULL, filename, MAX_PATH) == 0)",
        "DWORD filename_length = MAX_PATH;\n        if (!QueryFullProcessImageName(processHandle, 0, filename, &filename_length))",
    )
    replace_once(
        certificate,
        "\tif (!VerifyEmbeddedSignature(exePathSelf.c_str())) {",
        """    // A project-private pipe must terminate in the exact paired Elo helper.
    wstring elo_remote;
    if (!GetExePathFromProcessId(remote_pid, elo_remote)) return false;
    auto separator = exePathSelf.find_last_of(L"\\\\/");
    if (separator == wstring::npos) return false;
    auto directory = exePathSelf.substr(0, separator + 1);
    bool control = _wcsicmp(exePathSelf.substr(separator + 1).c_str(), L"elo-vault-control.exe") == 0;
    auto expected = directory + (control ? L"elo-vault-host.exe" : L"elo-vault-control.exe");
    if (_wcsicmp(expected.c_str(), elo_remote.c_str()) != 0) return false;
    if (control) {
        wchar_t value[32]{};
        DWORD length = GetEnvironmentVariableW(L"ELO_VAULT_HOST_PID", value, 32);
        if (length == 0 || length >= 32 || wcstoul(value, nullptr, 10) != remote_pid) return false;
    }
\tif (!VerifyEmbeddedSignature(exePathSelf.c_str())) {""",
    )


def prepare():
    BASE.mkdir(parents=True, exist_ok=True)
    unpack("nasm-3.02-win64.zip", BASE / "nasm")
    source = unpack("cppcryptfs-src.tar.gz", BASE / "cppcryptfs")
    rapid = unpack("rapidjson-src.tar.gz", BASE / "rapidjson")
    openssl = unpack("openssl-4.1.1.tar.gz", BASE / "openssl")
    sdk = unpack("dokan.zip", BASE / "dokan-sdk")
    dokan_source = unpack("dokany-source.tar.gz", BASE / "dokany")
    include = BASE / "dokan-include"
    (include / "dokan").mkdir(parents=True, exist_ok=True)
    for header, directory in [
        ("dokan.h", "dokan"),
        ("fileinfo.h", "dokan"),
        ("public.h", "sys"),
    ]:
        shutil.copyfile(dokan_source / directory / header, include / "dokan" / header)
    driver = fetch("Dokan_x64.msi")
    isolate_helper(source)
    configuration = openssl / "Configurations/10-main.conf"
    replace_once(configuration, "'/O2'", "'/O2 /Qspectre /guard:cf'")
    prefix = BASE / "openssl-built"
    for project in source.rglob("*.vcxproj"):
        text = project.read_text()
        import re

        text = re.sub(
            r"c:\\git\\openssl-amd64-static",
            lambda _: str(prefix),
            text,
            flags=re.IGNORECASE,
        )
        text = re.sub(
            r"c:\\Program Files\\OpenSSL",
            lambda _: str(prefix),
            text,
            flags=re.IGNORECASE,
        )
        text = re.sub(
            r"c:\\git\\rapidjson", lambda _: str(rapid), text, flags=re.IGNORECASE
        )
        text = text.replace(
            "C:\\Program Files\\Dokan\\Dokan Library-2.3.1\\include",
            str(include),
        )
        text = text.replace(str(dokan_source / "dokan"), str(include))
        text = text.replace(
            "C:\\Program Files\\Dokan\\Dokan Library-2.3.1\\lib\\dokan2.lib",
            str(sdk / "x64/Release/dokan2.lib"),
        )
        project.write_text(text)
    (BASE / "inputs.json").write_text(
        json.dumps(
            {
                name: {"url": url, "sha256": digest}
                for name, (url, digest) in INPUTS.items()
            },
            indent=2,
        )
        + "\n"
    )
    shutil.copyfile(driver, BASE / "Dokan_x64.msi")
    return BASE


if __name__ == "__main__":
    print(prepare())
