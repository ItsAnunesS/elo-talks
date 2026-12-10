import importlib.util
from pathlib import Path
import struct
import unittest

ROOT = Path(__file__).resolve().parents[1]
spec = importlib.util.spec_from_file_location(
    "windows_icon", ROOT / "scripts/windows_icon.py"
)
icons = importlib.util.module_from_spec(spec)
spec.loader.exec_module(icons)


class WindowsIconTests(unittest.TestCase):
    def test_ico_images_become_native_group_resources_without_reencoding(self):
        image = (ROOT / "src-tauri/icons/32x32.png").read_bytes()
        entry = struct.pack("<BBBBHHII", 32, 32, 0, 0, 1, 32, len(image), 22)
        group, images = icons.icon_resources(
            struct.pack("<HHH", 0, 1, 1) + entry + image
        )
        self.assertEqual(
            group,
            struct.pack(
                "<HHHBBBBHHIH", 0, 1, 1, 32, 32, 0, 0, 1, 32, len(image), 30000
            ),
        )
        self.assertEqual(images, [(30000, image)])

    def test_application_ico_is_accepted_and_invalid_archives_are_rejected(self):
        original = (ROOT / "src-tauri/icons/icon.ico").read_bytes()
        group, images = icons.icon_resources(original)
        self.assertGreater(len(images), 0)
        self.assertEqual(len(group), 6 + 14 * len(images))
        for malformed in [
            b"",
            b"broken",
            struct.pack("<HHH", 0, 2, 1),
            original[:10],
            original[:-1],
        ]:
            with self.assertRaises(ValueError):
                icons.icon_resources(malformed)
        for offset, size in [(0, 4), (22, 0), (0xFFFFFFFF, 4), (22, 0xFFFFFFFF)]:
            with self.assertRaises(ValueError):
                icons.icon_resources(
                    struct.pack(
                        "<HHHBBBBHHII", 0, 1, 1, 32, 32, 0, 0, 1, 32, size, offset
                    )
                    + b"data"
                )

    def test_signed_inputs_are_rejected_and_executable_code_changes_are_detected(self):
        image = bytearray(1024)
        image[:2] = b"MZ"
        struct.pack_into("<I", image, 60, 128)
        image[128:132] = b"PE\0\0"
        struct.pack_into("<H", image, 134, 1)
        struct.pack_into("<H", image, 148, 240)
        struct.pack_into("<H", image, 152, 0x20B)
        table = 152 + 240
        image[table : table + 8] = b".text\0\0\0"
        struct.pack_into("<II", image, table + 16, 16, 512)
        struct.pack_into("<I", image, table + 36, 0x60000020)
        before = icons.code_sections(image)
        image[513] ^= 1
        self.assertNotEqual(icons.code_sections(image), before)
        struct.pack_into("<II", image, 152 + 112 + 32, 1024, 100)
        with self.assertRaisesRegex(ValueError, "Authenticode"):
            icons.code_sections(image)
