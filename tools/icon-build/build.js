const sharp = require("sharp");
const fs = require("fs");
(async () => {
  const jobs = [["openai.svg", "codex.png"], ["claude.svg", "claude.png"]];
  for (const [src, out] of jobs) {
    const svg = fs.readFileSync(src);
    await sharp(svg, { density: 384 })
      .resize(96, 96, { fit: "contain", background: { r: 0, g: 0, b: 0, alpha: 0 } })
      .png()
      .toFile(`../../apps/taskbar-spike/assets/${out}`);
    console.log("wrote", out);
  }
})();
