// Keel Design Mode 纯逻辑工具模块
// 同时兼容浏览器经典脚本（globalThis.KeelInspector）与 Node ESM 测试导入（module.exports）

/**
 * 清洗并读取元素标签名（小写）
 * @param {any} el
 * @returns {string}
 */
function getElementTagName(el) {
  const raw = (el && (el.tagName || el.nodeName)) || 'div';
  return String(raw).toLowerCase();
}

/**
 * 读取元素属性值（兼容真实 DOM Element 与测试用轻量 Mock 对象）
 * @param {any} el
 * @param {string} name
 * @returns {string}
 */
function getElementAttr(el, name) {
  if (!el) return '';
  if (typeof el.getAttribute === 'function') {
    return el.getAttribute(name) || '';
  }
  if (el.attributes && typeof el.attributes === 'object') {
    const val = el.attributes[name];
    return typeof val === 'string' ? val : '';
  }
  return '';
}

/**
 * 转义 CSS 标识符（兼容无全局 CSS.escape 的 Node 环境）
 * @param {string} ident
 * @returns {string}
 */
function escapeCssIdent(ident) {
  const str = String(ident);
  if (typeof CSS !== 'undefined' && CSS && typeof CSS.escape === 'function') {
    return CSS.escape(str);
  }
  return str.replace(/([!"#$%&'()*+,./:;<=>?@[\\\]^`{|}~\s])/g, '\\$1');
}

/**
 * 转义 CSS 属性选择器引号内容
 * @param {string} value
 * @returns {string}
 */
function escapeCssAttrValue(value) {
  return String(value).replace(/\\/g, '\\\\').replace(/"/g, '\\"');
}

/**
 * 提取元素上可用于稳定定位的 CSS 类名（过滤 Keel 覆盖层临时类与非法/超长类名）
 * @param {any} el
 * @returns {string[]}
 */
function getMeaningfulClasses(el) {
  if (!el) return [];
  let rawList = [];
  if (el.classList && typeof el.classList[Symbol.iterator] === 'function') {
    rawList = Array.from(el.classList);
  } else if (typeof el.className === 'string') {
    rawList = el.className.split(/\s+/);
  }
  return rawList
    .map((c) => String(c).trim())
    .filter((c) => c.length > 0 && c.length <= 48 && !c.startsWith('keel-design-'))
    .slice(0, 2);
}

/**
 * 检查选择器在文档中是否唯一匹配单个元素（若无 ownerDocument 则视为可接受）
 * @param {any} el
 * @param {string} selector
 * @returns {boolean}
 */
function isSelectorUnique(el, selector) {
  const doc = el && el.ownerDocument;
  if (!doc || typeof doc.querySelectorAll !== 'function') {
    return true;
  }
  try {
    return doc.querySelectorAll(selector).length === 1;
  } catch {
    return false;
  }
}

/**
 * 计算元素在同级同标签节点中的 1-based `:nth-of-type` 序号与同标签总数
 * @param {any} el
 * @param {string} tag
 * @returns {{ index: number, total: number }}
 */
function getNthOfTypeInfo(el, tag) {
  const parent = el && el.parentElement;
  if (!parent || !parent.children) {
    return { index: 1, total: 1 };
  }
  const children = Array.from(parent.children);
  const sameTagSiblings = children.filter((child) => getElementTagName(child) === tag);
  const idx = sameTagSiblings.indexOf(el);
  if (idx === -1) {
    return { index: 1, total: sameTagSiblings.length || 1 };
  }
  return { index: idx + 1, total: sameTagSiblings.length };
}

/**
 * 优先生成简洁稳定的 CSS 选择器（`#id` / `data-testid` / `tag.class:nth-of-type`）
 * @param {any} el
 * @returns {string}
 */
function buildUniqueSelector(el) {
  if (!el || typeof el !== 'object') {
    return '';
  }

  // 1. 优先使用稳定 #id
  const rawId = typeof el.id === 'string' ? el.id.trim() : '';
  if (rawId && !rawId.startsWith('keel-design-')) {
    const idSel = `#${escapeCssIdent(rawId)}`;
    if (isSelectorUnique(el, idSel)) {
      return idSel;
    }
  }

  // 2. 其次使用 data-testid
  const testId = getElementAttr(el, 'data-testid').trim();
  if (testId) {
    const testIdSel = `[data-testid="${escapeCssAttrValue(testId)}"]`;
    if (isSelectorUnique(el, testIdSel)) {
      return testIdSel;
    }
  }

  // 3. 逐层向上构建 tag.class:nth-of-type 路径（最多 6 层）
  const segments = [];
  let current = el;
  for (let depth = 0; current && depth < 6; depth += 1) {
    const tag = getElementTagName(current);

    if (current !== el) {
      const ancestorId = typeof current.id === 'string' ? current.id.trim() : '';
      if (ancestorId && !ancestorId.startsWith('keel-design-')) {
        const ancestorSel = `#${escapeCssIdent(ancestorId)}`;
        segments.unshift(ancestorSel);
        if (isSelectorUnique(el, segments.join(' > '))) {
          break;
        }
        current = current.parentElement;
        continue;
      }

      const ancestorTestId = getElementAttr(current, 'data-testid').trim();
      if (ancestorTestId) {
        segments.unshift(`[data-testid="${escapeCssAttrValue(ancestorTestId)}"]`);
        if (isSelectorUnique(el, segments.join(' > '))) {
          break;
        }
        current = current.parentElement;
        continue;
      }
    }

    const classes = getMeaningfulClasses(current).map((c) => `.${escapeCssIdent(c)}`);
    let segment = `${tag}${classes.join('')}`;

    if (tag !== 'html' && tag !== 'body') {
      const { index, total } = getNthOfTypeInfo(current, tag);
      if (total > 1) {
        segment += `:nth-of-type(${index})`;
      }
    }

    segments.unshift(segment);

    const candidate = segments.join(' > ');
    if (tag === 'body' || tag === 'html') {
      break;
    }
    if (el.ownerDocument && typeof el.ownerDocument.querySelectorAll === 'function') {
      if (isSelectorUnique(el, candidate)) {
        break;
      }
    }
    current = current.parentElement;
  }

  return segments.join(' > ');
}

const KEY_COMPUTED_STYLE_PROPS = [
  'display',
  'position',
  'flex-direction',
  'justify-content',
  'align-items',
  'gap',
  'grid-template-columns',
  'width',
  'height',
  'padding',
  'margin',
  'font-family',
  'font-size',
  'font-weight',
  'line-height',
  'letter-spacing',
  'text-align',
  'color',
  'background-color',
  'border',
  'border-radius',
  'box-shadow',
  'opacity',
];

function kebabToCamel(prop) {
  return prop.replace(/-([a-z])/g, (_, ch) => ch.toUpperCase());
}

function readStyleValue(styleObj, prop) {
  if (!styleObj || typeof styleObj !== 'object') {
    return '';
  }
  let raw = '';
  if (typeof styleObj.getPropertyValue === 'function') {
    raw = styleObj.getPropertyValue(prop);
  }
  if (!raw && typeof styleObj[prop] === 'string') {
    raw = styleObj[prop];
  }
  if (!raw) {
    const camel = kebabToCamel(prop);
    if (typeof styleObj[camel] === 'string') {
      raw = styleObj[camel];
    }
  }
  return typeof raw === 'string' ? raw.trim() : '';
}

function isZeroPxValue(val) {
  return /^(0|0px)(\s+(0|0px)){0,3}$/i.test(val.trim());
}

/**
 * 精选布局、尺寸、字体、颜色、圆角、间距等关键计算样式并剔除默认值噪点
 * @param {any} styleObj
 * @returns {Record<string, string>}
 */
function pickKeyComputedStyles(styleObj) {
  if (!styleObj || typeof styleObj !== 'object') {
    return {};
  }

  const displayVal = readStyleValue(styleObj, 'display');
  const isFlexOrGrid = displayVal.includes('flex') || displayVal.includes('grid');
  const result = {};

  for (const prop of KEY_COMPUTED_STYLE_PROPS) {
    const val = readStyleValue(styleObj, prop);
    if (!val) continue;

    // 过滤各类默认无效噪点值
    if (prop === 'position' && val === 'static') continue;
    if (prop === 'opacity' && (val === '1' || val === '1.0')) continue;
    if (prop === 'box-shadow' && val === 'none') continue;
    if (prop === 'grid-template-columns' && val === 'none') continue;
    if (prop === 'text-align' && (val === 'start' || val === 'normal')) continue;
    if (prop === 'letter-spacing' && (val === 'normal' || isZeroPxValue(val))) continue;
    if (prop === 'line-height' && val === 'normal') continue;
    if ((prop === 'width' || prop === 'height') && val === 'auto') continue;
    if ((prop === 'padding' || prop === 'margin' || prop === 'border-radius') && isZeroPxValue(val)) {
      continue;
    }
    if (
      prop === 'background-color' &&
      (val === 'transparent' || val === 'rgba(0, 0, 0, 0)' || val === 'rgba(0,0,0,0)')
    ) {
      continue;
    }
    if (prop === 'border' && (val === 'none' || /^0(px)?\s+none\b/i.test(val))) {
      continue;
    }
    if (
      (prop === 'flex-direction' ||
        prop === 'justify-content' ||
        prop === 'align-items' ||
        prop === 'gap' ||
        prop === 'grid-template-columns') &&
      !isFlexOrGrid
    ) {
      continue;
    }
    if (
      (prop === 'justify-content' || prop === 'align-items') &&
      (val === 'normal' || val === 'stretch' || val === 'flex-start')
    ) {
      continue;
    }
    if (prop === 'gap' && (val === 'normal' || isZeroPxValue(val))) {
      continue;
    }
    if (prop === 'font-weight' && (val === '400' || val === 'normal')) {
      continue;
    }
    if (prop !== 'display' && val === 'none') {
      continue;
    }

    result[prop] = val;
  }

  return result;
}

/**
 * 清除 HTML 片段中的 `<script>` / `<style>` 标签、内联 `on*=` 事件属性与 `javascript:` 链接，
 * 并按 Unicode 码点边界安全截断至 `maxChars` 个字符。
 * @param {string} html
 * @param {number} [maxChars=1500]
 * @returns {string}
 */
function sanitizeHtmlSnippet(html, maxChars = 1500) {
  if (typeof html !== 'string' || !html) {
    return '';
  }

  let cleaned = html
    // 移除 <script> 与 <style> 块及孤立标签
    .replace(/<script\b[^>]*>[\s\S]*?<\/script>/gi, '')
    .replace(/<script\b[^>]*>/gi, '')
    .replace(/<style\b[^>]*>[\s\S]*?<\/style>/gi, '')
    .replace(/<style\b[^>]*>/gi, '')
    // 移除内联事件处理属性（支持双引号、单引号与无引号值）
    .replace(/\s+on[a-z0-9_-]+\s*=\s*(?:"[^"]*"|'[^']*'|[^\s>]+)/gi, '')
    // 阻断 href/src 中的 javascript: 协议
    .replace(/(\s+(?:href|src|action|formaction)\s*=\s*)(["'])\s*javascript:[\s\S]*?\2/gi, '$1$2#$2')
    .replace(/(\s+(?:href|src|action|formaction)\s*=\s*)javascript:[^\s>]+/gi, '$1"#"')
    .trim();

  const limit = Number.isFinite(maxChars) ? Math.max(0, Math.floor(maxChars)) : 1500;
  if (limit === 0) {
    return '';
  }

  const chars = Array.from(cleaned);
  if (chars.length <= limit) {
    return cleaned;
  }
  if (limit <= 3) {
    return chars.slice(0, limit).join('');
  }
  return `${chars.slice(0, limit - 3).join('')}...`;
}

/**
 * 构造标准 JSON-RPC 2.0 `design.send_context` 请求对象
 * @param {number|string} id
 * @param {Record<string, any>} payload
 */
function buildDesignRpcRequest(id, payload) {
  const safe = payload && typeof payload === 'object' ? payload : {};
  const rect =
    safe.rect && typeof safe.rect === 'object'
      ? {
          x: Number(safe.rect.x ?? 0),
          y: Number(safe.rect.y ?? 0),
          width: Number(safe.rect.width ?? 0),
          height: Number(safe.rect.height ?? 0),
        }
      : null;

  return {
    jsonrpc: '2.0',
    id,
    method: 'design.send_context',
    params: {
      worktree_id: String(safe.worktree_id ?? ''),
      page_url: String(safe.page_url ?? ''),
      selector: String(safe.selector ?? ''),
      tag_name: String(safe.tag_name ?? ''),
      text_preview: String(safe.text_preview ?? ''),
      rect,
      computed_styles:
        safe.computed_styles && typeof safe.computed_styles === 'object'
          ? safe.computed_styles
          : {},
      html_snippet: String(safe.html_snippet ?? ''),
      screenshot_data_url:
        typeof safe.screenshot_data_url === 'string' && safe.screenshot_data_url.trim()
          ? safe.screenshot_data_url
          : null,
      user_note: String(safe.user_note ?? ''),
    },
  };
}

// 挂载到浏览器全局上下文，供 content.js 与 Service Worker 直接使用
if (typeof globalThis !== 'undefined') {
  globalThis.KeelInspector = {
    buildUniqueSelector,
    pickKeyComputedStyles,
    sanitizeHtmlSnippet,
    buildDesignRpcRequest,
  };
}

// 兼容 Node CommonJS / ESM 静态命名导出检测，供 node --test 直接 import
if (typeof module === 'object' && module !== null && typeof module.exports === 'object') {
  module.exports = {
    buildUniqueSelector,
    pickKeyComputedStyles,
    sanitizeHtmlSnippet,
    buildDesignRpcRequest,
  };
}
