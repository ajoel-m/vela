"""Decode only validated stdin data; emit a fixed binary thumbnail response."""
import io
import resource
import struct
import sys
import warnings
import zlib

# The external watchdog caps wall time. This caps decoder allocations, including
# compressed image metadata. The interpreter never receives a source pathname.
resource.setrlimit(resource.RLIMIT_AS, (384 << 20, 384 << 20))
try:
    from PIL import Image, ImageFile, ImageOps
except ImportError:
    sys.exit(3)

Image.MAX_IMAGE_PIXELS = 16_000_000
ImageFile.LOAD_TRUNCATED_IMAGES = False
warnings.simplefilter("error", Image.DecompressionBombWarning)


def check_png(data):
    offset = 8
    view = memoryview(data)
    while offset + 12 <= len(data):
        size, kind = struct.unpack_from(">I4s", data, offset)
        end = offset + 8 + size
        if end + 4 > len(data):
            break
        if (offset == 8) != (kind == b"IHDR") or kind in (b"acTL", b"fcTL", b"fdAT"):
            raise ValueError("unexpected PNG structure or animation")
        crc, = struct.unpack_from(">I", data, end)
        if crc != zlib.crc32(view[offset + 4:end]):
            raise ValueError("invalid PNG checksum")
        offset = end + 4
        if kind == b"IEND" and size == 0 and offset == len(data):
            return
        if kind == b"IEND":
            break
    raise ValueError("missing or misplaced PNG end")


def check_jpeg_end(data):
    offset, scan = 2, False
    while offset < len(data):
        if scan:
            offset = data.find(b"\xff", offset)
        if offset < 0 or data[offset] != 0xFF:
            break
        while offset < len(data) and data[offset] == 0xFF:
            offset += 1
        if offset == len(data):
            break
        marker = data[offset]
        offset += 1
        if marker == 0xD9 and offset == len(data):
            return
        if scan and (marker == 0 or 0xD0 <= marker <= 0xD7):
            continue
        if marker < 0xC0 or 0xD0 <= marker <= 0xD9 or offset + 2 > len(data):
            break
        length, = struct.unpack_from(">H", data, offset)
        if length < 2 or offset + length > len(data):
            break
        offset += length
        scan = marker == 0xDA
    raise ValueError("missing or misplaced JPEG end")


def decode(data):
    if len(data) > 16 << 20:
        raise ValueError("input too large")
    if data.startswith(b"\x89PNG\r\n\x1a\n"):
        check_png(data)
        format_name, kind = "PNG", b"P"
    elif data.startswith(b"\xff\xd8\xff"):
        check_jpeg_end(data)
        format_name, kind = "JPEG", b"J"
    else:
        raise ValueError("unsupported or incomplete image")

    with Image.open(io.BytesIO(data), formats=[format_name]) as image:
        if image.format != format_name or getattr(image, "is_animated", False):
            raise ValueError("animated image")
        if max(image.size) > 8192:
            raise ValueError("image dimensions too large")
        image.verify()
    with Image.open(io.BytesIO(data), formats=[format_name]) as image:
        image.load()
        oriented = ImageOps.exif_transpose(image)
        width, height = oriented.size
        rgba = oriented.convert("RGBA")
        rgba.thumbnail((32, 20), Image.Resampling.LANCZOS)
        tw, th = rgba.size
        thumb = Image.new("RGB", (tw, th), (24, 24, 24))
        thumb.paste(rgba, mask=rgba.getchannel("A"))
        return struct.pack(">cIIBB", kind, width, height, tw, th) + thumb.tobytes()


try:
    sys.stdout.buffer.write(decode(sys.stdin.buffer.read((16 << 20) + 1)))
except (OSError, SyntaxError, ValueError, Image.DecompressionBombError,
        Image.DecompressionBombWarning, MemoryError):
    sys.exit(2)
