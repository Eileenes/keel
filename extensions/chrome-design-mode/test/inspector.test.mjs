import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import test from 'node:test';
import { fileURLToPath } from 'node:url';
import {
  buildDesignRpcRequest,
  buildUniqueSelector,
  pickKeyComputedStyles,
  sanitizeHtmlSnippet,
} from '../lib/inspector.js';

function makeMockElement({
  tagName = 'div',
  id = '',
  className = '',
  attributes = {},
  parentElement = null,
  children = [],
} = {}) {
  return {
    tagName: tagName.toUpperCase(),
    id,
    className,
    attributes,
    getAttribute(name) {
      return Object.prototype.hasOwnProperty.call(attributes, name)
        ? attributes[name]
        : null;
    },
    parentElement,
    children,
  };
}

test('buildUniqueSelector 优先生成 #id、data-testid，并回退到 tag.class:nth-of-type', () => {
  // 1. 优先 #id
  const withId = makeMockElement({ tagName: 'button', id: 'checkout-submit', className: 'btn primary' });
  assert.equal(buildUniqueSelector(withId), '#checkout-submit');

  // 2. 次优 data-testid
  const withTestId = makeMockElement({
    tagName: 'button',
    className: 'btn keel-design-hover',
    attributes: { 'data-testid': 'save-settings-btn' },
  });
  assert.equal(buildUniqueSelector(withTestId), '[data-testid="save-settings-btn"]');

  // 3. 兄弟节点歧义时生成 tag.class:nth-of-type 路径，并忽略 keel-design-* 临时类
  const section = makeMockElement({ tagName: 'section', id: 'pricing-grid' });
  const card1 = makeMockElement({
    tagName: 'div',
    className: 'plan-card featured keel-design-active',
    parentElement: section,
  });
  const card2 = makeMockElement({
    tagName: 'div',
    className: 'plan-card keel-design-hover',
    parentElement: section,
  });
  section.children = [card1, card2];

  const btn1 = makeMockElement({ tagName: 'button', className: 'cta-btn', parentElement: card2 });
  const btn2 = makeMockElement({ tagName: 'button', className: 'cta-btn', parentElement: card2 });
  card2.children = [btn1, btn2];

  assert.equal(
    buildUniqueSelector(btn2),
    '#pricing-grid > div.plan-card:nth-of-type(2) > button.cta-btn:nth-of-type(2)',
  );
});

test('pickKeyComputedStyles 保留核心视觉与布局属性并过滤默认值噪点', () => {
  const picked = pickKeyComputedStyles({
    display: 'flex',
    position: 'static',
    'flex-direction': 'column',
    'justify-content': 'space-between',
    'align-items': 'normal',
    gap: '12px',
    width: '320px',
    height: 'auto',
    padding: '12px 16px',
    margin: '0px',
    'font-size': '14px',
    'font-weight': '600',
    'line-height': 'normal',
    color: 'rgb(244, 244, 245)',
    'background-color': 'rgba(0, 0, 0, 0)',
    border: '0px none rgb(0, 0, 0)',
    'border-radius': '10px',
    'box-shadow': 'none',
    opacity: '1',
  });

  assert.deepEqual(picked, {
    display: 'flex',
    'flex-direction': 'column',
    'justify-content': 'space-between',
    gap: '12px',
    width: '320px',
    padding: '12px 16px',
    'font-size': '14px',
    'font-weight': '600',
    color: 'rgb(244, 244, 245)',
    'border-radius': '10px',
  });
});

test('sanitizeHtmlSnippet 清除 script/style、内联 on*= 与 javascript: 协议并安全截断中文', () => {
  const dirtyHtml = `
    <div id="hero" onclick="stealCookies()" onmouseover='alert(1)'>
      <style>.x { color: red; }</style>
      <a href="javascript:alert(2)" onload=evil()>点击跳转</a>
      <script>fetch("https://evil.test");</script>
      <span>你好世界Keel设计模式测试文本</span>
    </div>
  `;

  const cleaned = sanitizeHtmlSnippet(dirtyHtml, 1500);
  assert.ok(!/<script/i.test(cleaned), '不应保留 script 标签');
  assert.ok(!/<style/i.test(cleaned), '不应保留 style 标签');
  assert.ok(!/\sonclick=/i.test(cleaned), '不应保留 onclick 属性');
  assert.ok(!/\sonmouseover=/i.test(cleaned), '不应保留 onmouseover 属性');
  assert.ok(!/\sonload=/i.test(cleaned), '不应保留 onload 属性');
  assert.ok(!/javascript:/i.test(cleaned), '不应保留 javascript: 协议');
  assert.ok(cleaned.includes('你好世界Keel设计模式测试文本'));

  // 验证多字节中文与 Emoji 截断不产生乱码（替代字符 U+FFFD）
  const longChinese = `<p>${'中🎨'.repeat(40)}</p>`;
  const truncated = sanitizeHtmlSnippet(longChinese, 20);
  assert.ok(Array.from(truncated).length <= 20);
  assert.ok(truncated.endsWith('...'));
  assert.ok(!truncated.includes('\uFFFD'), '截断不能产生 UTF-16 代理对撕裂乱码');
});

test('buildDesignRpcRequest 构造标准 JSON-RPC 2.0 design.send_context 请求', () => {
  const req = buildDesignRpcRequest(42, {
    worktree_id: 'wt-ui-1',
    page_url: 'http://127.0.0.1:14010/',
    selector: '#submit-btn',
    tag_name: 'button',
    text_preview: '提交',
    rect: { x: 10, y: 20, width: 100, height: 36 },
    computed_styles: { 'border-radius': '8px' },
    html_snippet: '<button id="submit-btn">提交</button>',
    screenshot_data_url: 'data:image/png;base64,iVBORw0KGgo=',
    user_note: '改成祖母绿圆角',
  });

  assert.equal(req.jsonrpc, '2.0');
  assert.equal(req.id, 42);
  assert.equal(req.method, 'design.send_context');
  assert.equal(req.params.worktree_id, 'wt-ui-1');
  assert.equal(req.params.selector, '#submit-btn');
  assert.deepEqual(req.params.rect, { x: 10, y: 20, width: 100, height: 36 });
  assert.equal(req.params.user_note, '改成祖母绿圆角');
});

test('manifest.json 声明的全部品牌图标 PNG 均存在且为合法 PNG 文件', () => {
  const extRoot = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
  const manifest = JSON.parse(fs.readFileSync(path.join(extRoot, 'manifest.json'), 'utf8'));
  const iconPaths = new Set([
    ...Object.values(manifest.icons ?? {}),
    ...Object.values(manifest.action?.default_icon ?? {}),
  ]);
  assert.ok(iconPaths.size >= 4, '应声明至少 16/32/48/128 四档扩展图标');
  for (const relPath of iconPaths) {
    const absPath = path.join(extRoot, relPath);
    assert.ok(fs.existsSync(absPath), `缺少扩展图标文件: ${relPath}`);
    const buf = fs.readFileSync(absPath);
    assert.deepEqual(Array.from(buf.subarray(0, 4)), [0x89, 0x50, 0x4e, 0x47], `${relPath} 非有效 PNG`);
  }
});
