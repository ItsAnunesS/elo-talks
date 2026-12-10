"""Brand the pinned CEF bootstrap's icon resources without changing executable code."""

import argparse
import ctypes
from ctypes import wintypes
import hashlib
from pathlib import Path
import struct

GROUP_ID = 32512  # IDI_APPLICATION in the pinned official CEF bootstrap.
LANGUAGE = 1033


def icon_resources(data):
    if len(data) < 6 or len(data) > 16 * 1024 * 1024:
        raise ValueError("Invalid application icon size")
    reserved, kind, count = struct.unpack_from("<HHH", data)
    if reserved or kind != 1 or not 1 <= count <= 256:
        raise ValueError("Invalid ICO header")
    directory_end = 6 + 16 * count
    if directory_end > len(data):
        raise ValueError("Truncated ICO directory")
    group, images = bytearray(data[:6]), []
    for index in range(count):
        entry = data[6 + 16 * index : 22 + 16 * index]
        size, offset = struct.unpack_from("<II", entry, 8)
        if not size or offset < directory_end or offset + size > len(data):
            raise ValueError("Invalid ICO image bounds")
        resource_id = 30000 + index
        group.extend(entry[:12] + struct.pack("<H", resource_id))
        images.append((resource_id, data[offset : offset + size]))
    return bytes(group), images


def code_sections(data):
    """Reject signed inputs and retain a digest of every executable/code section."""
    if len(data) < 64 or data[:2] != b"MZ":
        raise ValueError("Invalid bootstrap executable")
    pe = struct.unpack_from("<I", data, 60)[0]
    if data[pe : pe + 4] != b"PE\0\0":
        raise ValueError("Invalid PE signature")
    optional = pe + 24
    if struct.unpack_from("<H", data, optional)[0] != 0x20B:
        raise ValueError("The Windows x64 bootstrap is required")
    if any(struct.unpack_from("<II", data, optional + 112 + 4 * 8)):
        raise ValueError("Refusing to modify an Authenticode-signed executable")
    sections = []
    table = optional + struct.unpack_from("<H", data, pe + 20)[0]
    for index in range(struct.unpack_from("<H", data, pe + 6)[0]):
        entry = table + 40 * index
        size, offset = struct.unpack_from("<II", data, entry + 16)
        flags = struct.unpack_from("<I", data, entry + 36)[0]
        if flags & (0x20 | 0x20000000):
            if offset + size > len(data):
                raise ValueError("Truncated executable section")
            sections.append(
                (
                    data[entry : entry + 8],
                    hashlib.sha256(data[offset : offset + size]).digest(),
                )
            )
    if not sections:
        raise ValueError("Bootstrap executable code missing")
    return sections


def embed(executable, icon):
    original_code = code_sections(executable.read_bytes())
    group, images = icon_resources(icon.read_bytes())
    kernel = ctypes.WinDLL("kernel32", use_last_error=True)
    signatures = {
        "LoadLibraryExW": (
            [wintypes.LPCWSTR, wintypes.HANDLE, wintypes.DWORD],
            wintypes.HMODULE,
        ),
        "FreeLibrary": ([wintypes.HMODULE], wintypes.BOOL),
        "FindResourceExW": (
            [wintypes.HMODULE, ctypes.c_void_p, ctypes.c_void_p, wintypes.WORD],
            ctypes.c_void_p,
        ),
        "LoadResource": ([wintypes.HMODULE, ctypes.c_void_p], ctypes.c_void_p),
        "LockResource": ([ctypes.c_void_p], ctypes.c_void_p),
        "SizeofResource": ([wintypes.HMODULE, ctypes.c_void_p], wintypes.DWORD),
        "BeginUpdateResourceW": ([wintypes.LPCWSTR, wintypes.BOOL], wintypes.HANDLE),
        "UpdateResourceW": (
            [
                wintypes.HANDLE,
                ctypes.c_void_p,
                ctypes.c_void_p,
                wintypes.WORD,
                ctypes.c_void_p,
                wintypes.DWORD,
            ],
            wintypes.BOOL,
        ),
        "EndUpdateResourceW": ([wintypes.HANDLE, wintypes.BOOL], wintypes.BOOL),
    }
    for name, (arguments, result) in signatures.items():
        function = getattr(kernel, name)
        function.argtypes, function.restype = arguments, result

    def read_resource(kind, name):
        # Data-only loading never runs the bootstrap or initializes Chromium.
        module = kernel.LoadLibraryExW(str(executable), None, 0x22)
        if not module:
            raise ctypes.WinError(ctypes.get_last_error())
        try:
            resource = kernel.FindResourceExW(module, kind, name, LANGUAGE)
            if not resource:
                raise ValueError("Expected bootstrap icon resource is missing")
            size = kernel.SizeofResource(module, resource)
            pointer = kernel.LockResource(kernel.LoadResource(module, resource))
            if not size or not pointer:
                raise ValueError("Could not read the bootstrap icon resource")
            return ctypes.string_at(pointer, size)
        finally:
            kernel.FreeLibrary(module)

    read_resource(14, GROUP_ID)
    original_manifest = read_resource(24, 1)
    handle = kernel.BeginUpdateResourceW(str(executable), False)
    if not handle:
        raise ctypes.WinError(ctypes.get_last_error())
    try:
        for kind, name, data in [(3, name, image) for name, image in images] + [
            (14, GROUP_ID, group)
        ]:
            buffer = ctypes.create_string_buffer(data)
            if not kernel.UpdateResourceW(
                handle, kind, name, LANGUAGE, buffer, len(data)
            ):
                raise ctypes.WinError(ctypes.get_last_error())
    except BaseException:
        kernel.EndUpdateResourceW(handle, True)
        raise
    if not kernel.EndUpdateResourceW(handle, False):
        raise ctypes.WinError(ctypes.get_last_error())
    if code_sections(executable.read_bytes()) != original_code:
        raise ValueError("Icon update changed bootstrap executable code")
    if read_resource(24, 1) != original_manifest:
        raise ValueError("Icon update changed the bootstrap application manifest")
    if read_resource(14, GROUP_ID) != group or any(
        read_resource(3, name) != data for name, data in images
    ):
        raise ValueError("Bootstrap icon verification failed")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--executable", type=Path, required=True)
    parser.add_argument("--icon", type=Path, required=True)
    args = parser.parse_args()
    embed(args.executable.resolve(strict=True), args.icon.resolve(strict=True))
    print("Verified application icon resources and unchanged bootstrap code")
