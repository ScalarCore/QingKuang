// Build-time only. Regenerate the ICO files with Node.js and sharp, then compile app.rc.
const fs = require('node:fs')
const path = require('node:path')
const sharp = require('sharp')
process.chdir(path.join(__dirname, '../assets'))

async function icon(name, source, sizes) {
  const header = Buffer.alloc(6 + sizes.length * 16)
  header.writeUInt16LE(1, 2)
  header.writeUInt16LE(sizes.length, 4)
  const frames = [header]
  let offset = header.length
  for (const [i, size] of sizes.entries()) {
    const png = await sharp(source).resize(size, size)
      .png({palette: true, colours: 128, dither: 0, compressionLevel: 9}).toBuffer()
    const at = 6 + i * 16
    header[at] = header[at+1] = size & 255
    header.writeUInt16LE(1, at + 4)
    header.writeUInt16LE(32, at + 6)
    header.writeUInt32LE(png.length, at + 8)
    header.writeUInt32LE(offset, at + 12)
    offset += png.length
    frames.push(png)
  }
  fs.writeFileSync(name + '.ico', Buffer.concat(frames))
}
Promise.all([
  icon('qingkuang', 'qingkuang.svg', [16, 20, 24, 32, 48, 64, 256]),
  icon('qingping', 'qingping.png', [48]),
  icon('qingqijian', 'qingqijian.png', [48]),
]).catch(error => { console.error(error); process.exitCode = 1 })
