#!/usr/bin/env node
// 从 assets/brand/*.svg 矢量源文件一键生成全平台高精度图标资产（macOS .icns、Web Favicon、Chrome 扩展多尺寸 PNG 与 README 品牌图）
import { execFileSync, spawn } from 'node:child_process';
import fs from 'node:fs/promises';
import os from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const __dirname = path.dirname(fileURLToPath(import.meta.url));
const ROOT_DIR = path.resolve(__dirname, '..');
const BRAND_DIR = path.join(ROOT_DIR, 'assets/brand');
const CHROME_BIN = '/Applications/Google Chrome.app/Contents/MacOS/Google Chrome';
const CDP_PORT = 9244;

const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

async function waitForHttp(url, timeoutMs = 12000) {
  const start = Date.now();
  while (Date.now() - start < timeoutMs) {
    try {
      const res = await fetch(url);
      if (res.ok) return;
    } catch {}
    await sleep(150);
  }
  throw new Error(`等待 Chrome CDP 超时: ${url}`);
}

class CdpRenderer {
  constructor(wsUrl) {
    this.ws = new WebSocket(wsUrl);
    this.seq = 1;
    this.pending = new Map();
    this.ready = new Promise((resolve, reject) => {
      this.ws.addEventListener('open', resolve);
      this.ws.addEventListener('error', reject);
    });
    this.ws.addEventListener('message', (ev) => {
      const msg = JSON.parse(String(ev.data));
      if (msg.id && this.pending.has(msg.id)) {
        const { resolve, reject } = this.pending.get(msg.id);
        this.pending.delete(msg.id);
        if (msg.error) reject(new Error(msg.error.message));
        else resolve(msg.result);
      }
    });
  }

  async send(method, params = {}) {
    await this.ready;
    const id = this.seq++;
    return new Promise((resolve, reject) => {
      this.pending.set(id, { resolve, reject });
      this.ws.send(JSON.stringify({ id, method, params }));
    });
  }

  async renderSvgToPng(svgContent, sizePx, outPath) {
    await this.send('Emulation.setDeviceMetricsOverride', {
      width: sizePx,
      height: sizePx,
      deviceScaleFactor: 1,
      mobile: false,
    });
    await this.send('Emulation.setDefaultBackgroundColorOverride', {
      color: { r: 0, g: 0, b: 0, a: 0 },
    });

    const html = `<!doctype html><html><head><style>
      html, body { margin: 0; padding: 0; width: ${sizePx}px; height: ${sizePx}px; overflow: hidden; background: transparent; }
      svg { display: block; width: ${sizePx}px; height: ${sizePx}px; }
    </style></head><body>${svgContent}</body></html>`;

    await this.send('Page.navigate', {
      url: `data:text/html;charset=utf-8,${encodeURIComponent(html)}`,
    });
    await sleep(160);

    const { data } = await this.send('Page.captureScreenshot', {
      format: 'png',
      fromSurface: true,
    });
    await fs.mkdir(path.dirname(outPath), { recursive: true });
    await fs.writeFile(outPath, Buffer.from(data, 'base64'));
  }

  close() {
    this.ws.close();
  }
}

async function main() {
  const appIconSvg = await fs.readFile(path.join(BRAND_DIR, 'keel-app-icon.svg'), 'utf8');
  const tileIconSvg = await fs.readFile(path.join(BRAND_DIR, 'keel-icon-tile.svg'), 'utf8');

  const chrome = spawn(
    CHROME_BIN,
    [
      '--headless=new',
      '--disable-gpu',
      '--no-sandbox',
      `--remote-debugging-port=${CDP_PORT}`,
      '--window-size=1024,1024',
      'about:blank',
    ],
    { stdio: 'ignore' },
  );

  const tmpIconsetDir = await fs.mkdtemp(path.join(os.tmpdir(), 'keel-iconset-'));
  const iconsetPath = path.join(tmpIconsetDir, 'Keel.iconset');
  await fs.mkdir(iconsetPath, { recursive: true });

  try {
    await waitForHttp(`http://127.0.0.1:${CDP_PORT}/json/version`);
    const targets = await (await fetch(`http://127.0.0.1:${CDP_PORT}/json/list`)).json();
    const pageTarget = targets.find((t) => t.type === 'page');
    if (!pageTarget?.webSocketDebuggerUrl) {
      throw new Error('未找到无头 Chrome 页面目标');
    }

    const renderer = new CdpRenderer(pageTarget.webSocketDebuggerUrl);
    await renderer.send('Page.enable');

    // 1. 生成 macOS .iconset 全 10 档官方分辨率并打包为 assets/brand/Keel.icns
    const macSpecs = [
      ['icon_16x16.png', 16, tileIconSvg],
      ['icon_16x16@2x.png', 32, tileIconSvg],
      ['icon_32x32.png', 32, tileIconSvg],
      ['icon_32x32@2x.png', 64, appIconSvg],
      ['icon_128x128.png', 128, appIconSvg],
      ['icon_128x128@2x.png', 256, appIconSvg],
      ['icon_256x256.png', 256, appIconSvg],
      ['icon_256x256@2x.png', 512, appIconSvg],
      ['icon_512x512.png', 512, appIconSvg],
      ['icon_512x512@2x.png', 1024, appIconSvg],
    ];
    for (const [name, size, svg] of macSpecs) {
      await renderer.renderSvgToPng(svg, size, path.join(iconsetPath, name));
    }

    const icnsOut = path.join(BRAND_DIR, 'Keel.icns');
    execFileSync('iconutil', ['-c', 'icns', iconsetPath, '-o', icnsOut]);
    console.log(`已生成 macOS 图标包: ${icnsOut}`);

    // 2. 生成 README / 品牌高清 PNG（512px 与 1024px）
    await renderer.renderSvgToPng(appIconSvg, 512, path.join(ROOT_DIR, 'docs/assets/keel-logo.png'));
    await renderer.renderSvgToPng(appIconSvg, 1024, path.join(BRAND_DIR, 'keel-app-icon-1024.png'));
    console.log('已生成品牌展示 PNG: docs/assets/keel-logo.png');

    // 3. 生成 Web UI Favicon 与 Apple Touch Icon
    const webPublicDir = path.join(ROOT_DIR, 'apps/web-ui/public');
    await fs.mkdir(webPublicDir, { recursive: true });
    await fs.copyFile(
      path.join(BRAND_DIR, 'keel-icon-tile.svg'),
      path.join(webPublicDir, 'favicon.svg'),
    );
    await renderer.renderSvgToPng(tileIconSvg, 32, path.join(webPublicDir, 'favicon-32.png'));
    await renderer.renderSvgToPng(tileIconSvg, 180, path.join(webPublicDir, 'apple-touch-icon.png'));
    console.log('已生成 Web UI 图标: apps/web-ui/public/favicon.*');

    // 4. 生成 Chrome Design Mode 扩展 16 / 32 / 48 / 128 PNG
    const extIconsDir = path.join(ROOT_DIR, 'extensions/chrome-design-mode/icons');
    for (const size of [16, 32, 48, 128]) {
      await renderer.renderSvgToPng(
        tileIconSvg,
        size,
        path.join(extIconsDir, `icon-${size}.png`),
      );
    }
    console.log('已生成 Chrome 扩展多尺寸图标: extensions/chrome-design-mode/icons/');

    renderer.close();
  } finally {
    chrome.kill('SIGTERM');
    await fs.rm(tmpIconsetDir, { recursive: true, force: true });
  }
}

main().catch((err) => {
  console.error(err);
  process.exit(1);
});
