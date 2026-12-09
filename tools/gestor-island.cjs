/* Bakes the static part of the Gestor de Instancia island from the legacy three.js scene
   (src/manager-world.worker.js + public/vendor/three-r128 of the legacy-webview2 branch).
   Development-only: the launcher draws the bake and animates water, fire and fireflies in WGSL.
   Usage: node tools/gestor-island.cjs <legacy checkout> */
const fs = require('node:fs');
const path = require('node:path');
const ref = path.resolve(process.argv[2] || process.env.IKA_LEGACY_DIR || (() => { throw new Error('Pass the legacy checkout'); })());
const { chromium } = require(require.resolve('playwright', { paths: [ref, process.cwd()] }));
const out = path.resolve('src/gestor/assets');
const worker = fs.readFileSync(path.join(ref, 'src/manager-world.worker.js'), 'utf8');
const vendor = (f) => fs.readFileSync(path.join(ref, 'public/vendor/three-r128', f), 'utf8');
const FILES = ['three.min.js', 'CopyShader.js', 'LuminosityHighPassShader.js', 'EffectComposer.js', 'RenderPass.js', 'ShaderPass.js', 'UnrealBloomPass.js'];
// Region of the 1000x1000 plate space that holds the island, its sea and glow.
const REGION = { x0: -60, y0: 440, x1: 1060, y1: 1100, s: 1.5 };

async function bake(cfg) {
  let src = window.__worker
    .replace(/let world = null, pendingT[\s\S]*$/, '')
    .replace(/const renderScale = \(w, h\) => [^;]+;/, 'const renderScale = () => 1;')
    .replace(/  return \{ resize, draw \};\r?\n\}/, '  self.__d = { scene, sea, SMALLW, renderer, composer, cam, waterMat, FIRE, renderReflection, clipPlane, maskData, MS, fs };\n  return { resize, draw };\n}');
  if (!src.includes('self.__d')) throw new Error('worker layout changed');
  const api = new Function('OffscreenCanvas', src + '; return { buildWorld, setConsts: (a,b,c,l) => { BASE_Y=a; HALF_W=b; HALF_H=c; layout=l; } };')(OffscreenCanvas);
  const { x0, y0, x1, y1, s } = cfg;
  const W = Math.round((x1 - x0) * s), H = Math.round((y1 - y0) * s);
  api.setConsts(905, 392, 96, { width: W, height: H, fullWidth: W, fullHeight: H, stageLeft: -x0 * s, stageTop: -y0 * s, stageWidth: 1000 * s, dpr: 1 });
  const cv = document.getElementById('c');
  const world = api.buildWorld(THREE, cv);
  world.resize();
  const d = self.__d, T = THREE, res = {};
  const grab = () => cv.toDataURL('image/png');
  world.draw(2);
  res.reference = grab();
  const points = d.scene.children.filter((o) => o.type === 'Points');
  const flames = [];
  d.scene.traverse((o) => { if (o.isMesh && o.material?.uniforms?.uTime === d.FIRE) flames.push(o); });
  const flameQuads = flames.map((m) => {
    m.updateMatrixWorld(true);
    const p = m.geometry.attributes.position, uv = m.geometry.attributes.uv, q = [];
    for (let i = 0; i < p.count; i++) { const v = new T.Vector3().fromBufferAttribute(p, i).applyMatrix4(m.matrixWorld); q.push([v.x, v.y, v.z, uv.getX(i), uv.getY(i)]); }
    return q;
  });
  points.forEach((p) => (p.visible = false));
  flames.forEach((m) => (m.visible = false));
  try { d.renderReflection(); } finally { d.clipPlane.constant = 1e6; }
  d.sea.visible = false;
  d.composer.render();
  res.island = grab();
  // The sea's reflection: the island mirrored under the water, drawn by the sea's own projection.
  d.scene.traverse((o) => { if (o.isMesh && o !== d.sea) { for (const m of [].concat(o.material)) m.colorWrite = false; } });
  d.sea.visible = true;
  d.sea.material = new T.ShaderMaterial({
    vertexShader: d.waterMat.vertexShader, uniforms: d.waterMat.uniforms, depthWrite: false, blending: T.NoBlending,
    fragmentShader: 'uniform sampler2D tRefl;varying vec4 vUvR;void main(){gl_FragColor=texture2DProj(tRefl,vUvR);}',
  });
  d.renderer.setRenderTarget(null);
  d.renderer.setClearColor(0, 0);
  d.renderer.clear();
  d.renderer.render(d.scene, d.cam);
  res.reflection = grab();
  d.cam.updateMatrixWorld();
  const vp = new T.Matrix4().multiplyMatrices(d.cam.projectionMatrix, d.cam.matrixWorldInverse);
  const mask = []; for (let n = 0; n < d.MS * d.MS; n++) mask.push(d.maskData[n * 4]);
  res.meta = { fireflies: d.fs, W, H, region: cfg, viewProj: vp.elements, view: d.waterMat.uniforms.uView.value.toArray(),
    lights: d.waterMat.uniforms.uLights.value.map((v) => v.toArray()), mask, maskSize: d.MS, ext: d.waterMat.uniforms.uExt.value, flames: flameQuads };
  return res;
}


// ---------- plates ----------
// The legacy buildPlates() draws every plate in the page; each one is baked around itself, at
// PLATE_S px per unit of the 1000x1000 space:
//   plate-face-N.png  shadow, photo, inner glow, the shadow of the plate above and the light
//   plate-glow-N.png  coverage of the edges: R = strokes of gradient A/H, G = of gradient C,
//                     B = the lip's glow line, A = the lip's thin line (each with its blur and mask)
//   plate-gradients.png  gradients A and C of every plate (256 px, unpremultiplied)
// so the launcher draws the same picture and moves the light along the edges itself.
const PLATE_S = 1.25;
const PLATE_BOX = { x0: -60, x1: 1060, up: 290, down: 330 };
async function bakePlates(page) {
  const src = fs.readFileSync(path.join(ref, 'src/manager-plates.js'), 'utf8')
    .replace(/^import .*$/m, 'const onTickAfterPaint = () => () => {};')
    .replace(/^export /gm, '').replace(/import\.meta\.url/g, 'location.href');
  const photos = Object.fromEntries(['overworld', 'nether', 'end', 'sift'].map((n) => [
    `/manager/plate-${n}.jpg`, 'data:image/jpeg;base64,' + fs.readFileSync(path.join(ref, 'public/manager', `plate-${n}.jpg`)).toString('base64')]));
  await page.setContent('<div id="stage" style="position:relative;width:1000px;height:1000px"></div>');
  await page.addScriptTag({ content: src + '\nwindow.buildPlates = buildPlates; window.PLATES = PLATES;' });
  return page.evaluate(async ({ photos, S, BOX }) => {
    const NS = 'http://www.w3.org/2000/svg';
    const stage = document.getElementById('stage');
    window.buildPlates(stage).draw(0, true);
    const defs = stage.querySelector('.mgr-plates-svg defs');
    const layers = [...stage.querySelectorAll('.mgr-plate-layer')];
    const out = { faces: [], glows: [], plates: window.PLATES.map((p) => p.y) };
    const draw = async (nodes, y0, y1, edit) => {
      const svg = document.createElementNS(NS, 'svg');
      svg.setAttribute('xmlns', NS);
      svg.setAttribute('xmlns:xlink', 'http://www.w3.org/1999/xlink');
      svg.setAttribute('viewBox', `${BOX.x0} ${y0} ${BOX.x1 - BOX.x0} ${y1 - y0}`);
      const w = Math.round((BOX.x1 - BOX.x0) * S), h = Math.round((y1 - y0) * S);
      svg.setAttribute('width', w);
      svg.setAttribute('height', h);
      svg.appendChild(defs.cloneNode(true));
      for (const n of nodes) {
        const g = document.createElementNS(NS, 'g');
        for (const c of n.childNodes) g.appendChild(c.cloneNode(true));
        svg.appendChild(g);
      }
      for (const img of svg.querySelectorAll('image')) img.setAttribute('href', photos[img.getAttribute('href')]);
      let text = new XMLSerializer().serializeToString(svg);
      if (edit) text = edit(text);
      const img = new Image();
      img.src = 'data:image/svg+xml;base64,' + btoa(unescape(encodeURIComponent(text)));
      await img.decode();
      const c = document.createElement('canvas');
      c.width = w;
      c.height = h;
      const x = c.getContext('2d', { willReadFrequently: true });
      x.drawImage(img, 0, 0);
      return { c, x, w, h };
    };
    // which strokes stay white in each channel of the glow picture
    const only = (keep, lipColor) => (text) => text
      .replace(/stroke="url\(#mgrp\d([AHC])\)"/g, (m, g) => (keep.includes(g) ? 'stroke="#ffffff"' : 'stroke="none"'))
      .replace(/(<path d="M[^"]*" fill="none" )stroke="(#[0-9a-f]{6})"/g, (m, pre, col) => pre + (col === lipColor ? 'stroke="#ffffff"' : 'stroke="none"'));
    for (let i = 0; i < window.PLATES.length; i++) {
      const p = window.PLATES[i];
      const y0 = p.y - BOX.up, y1 = p.y + BOX.down;
      const mine = layers.filter((l) => +l.dataset.p === i);
      const face = await draw(mine.filter((l) => l.classList.contains('is-face')), y0, y1);
      out.faces.push(face.c.toDataURL('image/png'));
      const glow = mine.filter((l) => l.classList.contains('is-glow'));
      const parts = [];
      for (const edit of [only('AH', '-'), only('C', '-'), only('', p.glow), only('', p.edge)]) parts.push(await draw(glow, y0, y1, edit));
      const { w, h } = parts[0];
      const c = document.createElement('canvas');
      c.width = w;
      c.height = h;
      const x = c.getContext('2d');
      const res = x.createImageData(w, h);
      const data = parts.map((q) => q.x.getImageData(0, 0, w, h).data);
      // RGB carry three coverages, alpha stays opaque so the PNG keeps them exactly; the fourth
      // (the lip's thin line) goes into a second picture.
      const res2 = x.createImageData(w, h);
      for (let n = 0; n < w * h; n++) {
        for (let k = 0; k < 3; k++) res.data[n * 4 + k] = data[k][n * 4 + 3];
        res.data[n * 4 + 3] = 255;
        res2.data[n * 4] = res2.data[n * 4 + 1] = res2.data[n * 4 + 2] = data[3][n * 4 + 3];
        res2.data[n * 4 + 3] = 255;
      }
      x.putImageData(res, 0, 0);
      out.glows.push(c.toDataURL('image/png'));
      x.putImageData(res2, 0, 0);
      out.lips = out.lips || [];
      out.lips.push(c.toDataURL('image/png'));
    }
    // gradients: 2 rows per plate (A, C), 256 samples, as the browser interpolates them
    const grad = document.createElement('canvas');
    grad.width = 256;
    grad.height = window.PLATES.length * 2;
    const gx = grad.getContext('2d');
    const rows = [];
    const gimg = gx.createImageData(256, window.PLATES.length * 2);
    for (let i = 0; i < window.PLATES.length; i++) {
      for (const g of ['A', 'C']) {
        const stops = [...document.getElementById(`mgrp${i}${g}`).querySelectorAll('stop')]
          .map((s) => [+s.getAttribute('offset'), s.getAttribute('stop-color'), +s.getAttribute('stop-opacity')]);
        const hex = (c) => [1, 3, 5].map((k) => parseInt(c.slice(k, k + 2), 16));
        const row = [];
        for (let k = 0; k < 256; k++) {
          const t = k / 256;
          let j = 0;
          while (j < stops.length - 2 && stops[j + 1][0] <= t) j++;
          const [o0, c0, a0] = stops[j], [o1, c1, a1] = stops[j + 1];
          const f = Math.min(1, Math.max(0, (t - o0) / Math.max(o1 - o0, 1e-6)));
          const ca = hex(c0), cb = hex(c1);
          row.push(...ca.map((v, n) => Math.round(v + (cb[n] - v) * f)), Math.round(255 * (a0 + (a1 - a0) * f)));
        }
        rows.push(row);
      }
    }
    gimg.data.set(rows.flat().map((v, n) => (n % 4 === 3 ? 255 : v)));
    gx.putImageData(gimg, 0, 0);
    const alphas = gx.createImageData(256, window.PLATES.length * 2);
    alphas.data.set(rows.flat().map((v, n, a) => (n % 4 === 3 ? 255 : a[n - (n % 4) + 3])));
    const ac = document.createElement('canvas'); ac.width = 256; ac.height = window.PLATES.length * 2; ac.getContext('2d').putImageData(alphas, 0, 0);
    return { faces: out.faces, glows: out.glows, lips: out.lips, gradColor: grad.toDataURL('image/png'), gradAlpha: ac.toDataURL('image/png'), size: [Math.round((BOX.x1 - BOX.x0) * S), Math.round((BOX.up + BOX.down) * S)], plates: out.plates };
  }, { photos, S: PLATE_S, BOX: PLATE_BOX });
}
(async () => {
  const browser = await chromium.launch({ args: ['--use-angle=d3d11', '--enable-gpu', '--ignore-gpu-blocklist'] });
  try {
    const page = await browser.newPage();
    page.on('pageerror', (e) => console.error(e.message));
    await page.setContent('<canvas id="c"></canvas>');
    for (const f of FILES) await page.addScriptTag({ content: vendor(f) });
    await page.evaluate((w) => (window.__worker = w), worker);
    const res = await page.evaluate(bake, REGION);
    const png = (url) => Buffer.from(url.split(',')[1], 'base64');
    fs.mkdirSync(path.resolve('scratch/gestor-reference'), { recursive: true });
    fs.writeFileSync(path.resolve('scratch/gestor-reference/island-reference.png'), png(res.reference));
    fs.writeFileSync(path.join(out, 'island.png'), png(res.island));
    fs.writeFileSync(path.join(out, 'island-reflection.png'), png(res.reflection));
    fs.writeFileSync(path.resolve('scratch/gestor-reference/island-meta.json'), JSON.stringify(res.meta));
    // what the launcher needs to animate the sea, the fire and the fireflies: island-scene.json and
    // the shore mask (192x192, one byte per texel) as island-mask.bin
    const m = res.meta;
    fs.writeFileSync(path.join(out, 'island-scene.json'), JSON.stringify({
      region: [m.region.x0, m.region.y0, m.region.x1, m.region.y1], viewProj: m.viewProj, view: m.view, ext: m.ext,
      lights: m.lights, flames: m.flames.map((q) => [q[2].slice(0, 3), q[1].slice(0, 3)]), fireflies: m.fireflies,
    }));
    fs.writeFileSync(path.join(out, 'island-mask.bin'), Buffer.from(m.mask));
    console.log('island', res.meta.W, 'x', res.meta.H);

    const plates = await bakePlates(page);
    const [w, h] = plates.size;
    for (let i = 0; i < plates.faces.length; i++) {
      fs.writeFileSync(path.join(out, `plate-face-${i}.png`), png(plates.faces[i]));
      fs.writeFileSync(path.join(out, `plate-glow-${i}.png`), png(plates.glows[i]));
      fs.writeFileSync(path.join(out, `plate-lip-${i}.png`), png(plates.lips[i]));
    }
    fs.writeFileSync(path.join(out, 'plate-gradients.png'), png(plates.gradColor));
    fs.writeFileSync(path.join(out, 'plate-gradients-alpha.png'), png(plates.gradAlpha));
    console.log('plates', w, 'x', h, plates.plates.join(','));
  } finally {
    await browser.close();
  }
})();




