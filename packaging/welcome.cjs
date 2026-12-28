// Generate the installer's 24-bit BMP directly from the app's vector artwork.
const fs = require('node:fs')
const sharp = require('sharp')
const mark = fs.readFileSync(__dirname + '/../assets/qingkuang.svg', 'utf8')
  .replace('width="256" height="256"', 'x="41" y="85" width="82" height="82"')
const svg = `<svg xmlns="http://www.w3.org/2000/svg" width="164" height="314">
  <rect width="164" height="314" fill="#edf4ff"/>
  <path fill="#deebff" d="M0 272l164-80v122H0z"/>
  <path fill="#c4ddff" d="M0 303l164-62v73H0z"/>
  <path fill="#a1c4ff" d="M42 64H27v16m110 0V64h-15M27 172v16h15m80 0h15v-16" stroke="#a1c4ff" stroke-width="3" fill-opacity="0"/>
  ${mark}
</svg>`
sharp(Buffer.from(svg)).removeAlpha().flip().raw().toBuffer().then(rgb => {
  const h = Buffer.alloc(54)
  h.write('BM'); h.writeUInt32LE(rgb.length+54,2); h.writeUInt32LE(54,10)
  h.writeUInt32LE(40,14); h.writeUInt32LE(164,18); h.writeUInt32LE(314,22)
  h.writeUInt16LE(1,26); h.writeUInt16LE(24,28); h.writeUInt32LE(rgb.length,34)
  for (let i=0;i<rgb.length;i+=3) {
    const r=rgb[i]; rgb[i]=rgb[i+2]; rgb[i+2]=r
  }
  fs.writeFileSync(__dirname+'/welcome.bmp', Buffer.concat([h,rgb]))
})
