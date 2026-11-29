import { mkdir, writeFile } from "node:fs/promises";

const target = new URL("../../apps/studio/src-tauri/icons/icon.ico", import.meta.url);
const size = 32;
const colors = size * size * 4;
const mask = size * 4;
const image = Buffer.alloc(40 + colors + mask);
image.writeUInt32LE(40, 0);
image.writeInt32LE(size, 4);
image.writeInt32LE(size * 2, 8);
image.writeUInt16LE(1, 12);
image.writeUInt16LE(32, 14);
image.writeUInt32LE(colors, 20);

for (let y = 0; y < size; y++) {
  for (let x = 0; x < size; x++) {
    const offset = 40 + ((size - 1 - y) * size + x) * 4;
    const stem = (x >= 6 && x <= 8) || (x >= 23 && x <= 25);
    const diagonal = Math.abs(Math.min(x - 8, 23 - x) - (y - 8)) <= 1;
    const mark = y >= 7 && ((stem && y <= 24) || (x >= 9 && x <= 22 && diagonal));
    image.set(mark ? [255, 255, 255, 255] : [120, 61, 25, 255], offset);
  }
}

const header = Buffer.alloc(22);
header.writeUInt16LE(1, 2);
header.writeUInt16LE(1, 4);
header[6] = size;
header[7] = size;
header.writeUInt16LE(1, 10);
header.writeUInt16LE(32, 12);
header.writeUInt32LE(image.length, 14);
header.writeUInt32LE(header.length, 18);
await mkdir(new URL("./", target), { recursive: true });
await writeFile(target, Buffer.concat([header, image]));
