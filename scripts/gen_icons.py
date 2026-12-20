#!/usr/bin/env python3
"""生成 Tauri 打包所需的最小 PNG/ICO 图标（仅用标准库，无 PIL 依赖）。

图标为纯色蓝底（与 packaging/item-api.svg 主色一致）。如需更精致的图标，
可替换输出文件为设计稿导出的 PNG/ICO；本脚本只保证 CI 与本地打包可跑通。
"""
import os
import struct
import zlib

COLOR = (31, 78, 121, 255)


def make_png(path, size):
    raw = bytearray()
    for _ in range(size):
        raw.append(0)  # filter: none
        raw.extend(bytes(COLOR) * size)

    def chunk(tag, data):
        body = struct.pack('>I', len(data)) + tag + data
        return body + struct.pack('>I', zlib.crc32(tag + data) & 0xFFFFFFFF)

    out = b'\x89PNG\r\n\x1a\n'
    out += chunk(b'IHDR', struct.pack('>IIBBBBB', size, size, 8, 6, 0, 0, 0))
    out += chunk(b'IDAT', zlib.compress(bytes(raw), 9))
    out += chunk(b'IEND', b'')
    with open(path, 'wb') as fh:
        fh.write(out)


def make_ico(path, sizes):
    images = []
    for size in sizes:
        tmp = f'_icon_{size}.png'
        make_png(tmp, size)
        images.append((size, open(tmp, 'rb').read()))
        os.remove(tmp)

    header = struct.pack('<HHH', 0, 1, len(images))
    offset = 6 + 16 * len(images)
    entries = b''
    payload = b''
    for size, blob in images:
        width = size % 256
        entries += struct.pack('<BBBBHHII', width, width, 0, 0, 1, 32, len(blob), offset)
        payload += blob
        offset += len(blob)
    with open(path, 'wb') as fh:
        fh.write(header + entries + payload)


if __name__ == '__main__':
    import sys
    out_dir = sys.argv[1] if len(sys.argv) > 1 else '.'
    os.makedirs(out_dir, exist_ok=True)
    make_png(os.path.join(out_dir, '32x32.png'), 32)
    make_png(os.path.join(out_dir, '128x128.png'), 128)
    make_png(os.path.join(out_dir, '128x128@2x.png'), 256)
    make_ico(os.path.join(out_dir, 'icon.ico'), [16, 32, 48, 256])
    print('icons generated in', out_dir)
