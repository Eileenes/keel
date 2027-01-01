// Keel Design Mode 按需注入页面拾取器（零常驻监听，退出即彻底销毁 DOM 与事件）

(() => {
  if (globalThis.__keelDesignPickerInitialized) {
    return;
  }
  globalThis.__keelDesignPickerInitialized = true;

  let active = false;
  let lockedElement = null;
  let hoveredElement = null;
  let currentWorktreeId = '';
  let currentWorktreeLabel = '';

  let rootHost = null;
  let shadowRoot = null;
  let highlightBox = null;
  let hudBadge = null;
  let composerPanel = null;
  let toastBanner = null;

  function ensureOverlayUi() {
    if (rootHost && document.documentElement.contains(rootHost)) {
      return;
    }

    rootHost = document.createElement('div');
    rootHost.id = 'keel-design-overlay-host';
    rootHost.setAttribute('data-keel-design-ui', 'true');
    rootHost.style.cssText =
      'position:fixed;inset:0;z-index:2147483647;pointer-events:none;margin:0;padding:0;';

    shadowRoot = rootHost.attachShadow({ mode: 'open' });
    shadowRoot.innerHTML = `
      <style>
        :host {
          all: initial;
          font-family: -apple-system, BlinkMacSystemFont, "SF Pro Text", "Segoe UI", sans-serif;
        }
        .keel-highlight {
          position: fixed;
          border: 2px solid #10b981;
          background: rgba(16, 185, 129, 0.12);
          border-radius: 4px;
          box-shadow: 0 0 0 1px rgba(6, 78, 59, 0.4);
          pointer-events: none;
          display: none;
          box-sizing: border-box;
          transition: all 40ms ease-out;
        }
        .keel-hud {
          position: fixed;
          display: none;
          pointer-events: none;
          background: rgba(9, 9, 11, 0.94);
          color: #ecfdf5;
          border: 1px solid rgba(16, 185, 129, 0.5);
          border-radius: 6px;
          padding: 4px 8px;
          font-family: ui-monospace, SFMono-Regular, Menlo, monospace;
          font-size: 11px;
          line-height: 1.4;
          box-shadow: 0 6px 20px rgba(0, 0, 0, 0.45);
          white-space: nowrap;
        }
        .keel-hud-sub {
          color: #a1a1aa;
          margin-left: 6px;
        }
        .keel-composer {
          position: fixed;
          right: 18px;
          bottom: 18px;
          width: 340px;
          background: #09090b;
          color: #f4f4f5;
          border: 1px solid #27272a;
          border-radius: 12px;
          padding: 12px;
          pointer-events: auto;
          display: none;
          box-shadow: 0 16px 40px rgba(0, 0, 0, 0.65);
          box-sizing: border-box;
        }
        .keel-header {
          display: flex;
          align-items: center;
          justify-content: space-between;
          margin-bottom: 8px;
        }
        .keel-title {
          font-size: 12px;
          font-weight: 600;
          color: #34d399;
        }
        .keel-wt-badge {
          font-family: ui-monospace, SFMono-Regular, Menlo, monospace;
          font-size: 10px;
          color: #a1a1aa;
          background: #18181b;
          border: 1px solid #27272a;
          border-radius: 6px;
          padding: 2px 6px;
          max-width: 170px;
          overflow: hidden;
          text-overflow: ellipsis;
          white-space: nowrap;
        }
        .keel-selector-box {
          font-family: ui-monospace, SFMono-Regular, Menlo, monospace;
          font-size: 11px;
          color: #e4e4e7;
          background: #18181b;
          border: 1px solid #27272a;
          border-radius: 6px;
          padding: 6px 8px;
          margin-bottom: 8px;
          word-break: break-all;
        }
        .keel-textarea {
          width: 100%;
          min-height: 76px;
          resize: vertical;
          box-sizing: border-box;
          background: #18181b;
          color: #f4f4f5;
          border: 1px solid #3f3f46;
          border-radius: 8px;
          padding: 8px;
          font-size: 12px;
          line-height: 1.45;
          outline: none;
          font-family: inherit;
        }
        .keel-textarea:focus {
          border-color: #10b981;
        }
        .keel-check-row {
          display: flex;
          align-items: center;
          gap: 6px;
          margin: 8px 0 10px;
          font-size: 11px;
          color: #a1a1aa;
          cursor: pointer;
          user-select: none;
        }
        .keel-actions {
          display: flex;
          justify-content: flex-end;
          gap: 8px;
        }
        .keel-btn {
          border-radius: 7px;
          padding: 6px 11px;
          font-size: 11.5px;
          font-weight: 500;
          cursor: pointer;
          border: 1px solid #3f3f46;
          background: #18181b;
          color: #e4e4e7;
        }
        .keel-btn:hover {
          background: #27272a;
        }
        .keel-btn-primary {
          background: #10b981;
          border-color: #10b981;
          color: #052e16;
          font-weight: 600;
        }
        .keel-btn-primary:hover {
          background: #34d399;
        }
        .keel-btn:disabled {
          opacity: 0.55;
          cursor: not-allowed;
        }
        .keel-error {
          margin-top: 6px;
          font-size: 11px;
          color: #fb7185;
          display: none;
        }
        .keel-toast {
          position: fixed;
          right: 18px;
          bottom: 18px;
          background: #064e3b;
          color: #ecfdf5;
          border: 1px solid #10b981;
          border-radius: 10px;
          padding: 9px 13px;
          font-size: 12px;
          box-shadow: 0 10px 28px rgba(0, 0, 0, 0.5);
          display: none;
          pointer-events: none;
        }
      </style>
      <div class="keel-highlight" id="keel-highlight"></div>
      <div class="keel-hud" id="keel-hud"></div>
      <div class="keel-composer" id="keel-composer">
        <div class="keel-header">
          <span class="keel-title">Keel Design Mode</span>
          <span class="keel-wt-badge" id="keel-wt-badge"></span>
        </div>
        <div class="keel-selector-box" id="keel-selector-box"></div>
        <textarea
          class="keel-textarea"
          id="keel-note-input"
          placeholder="描述你希望 Agent 如何修改该元素（样式、布局、交互等）..."
        ></textarea>
        <label class="keel-check-row">
          <input type="checkbox" id="keel-shot-toggle" checked />
          <span>附带当前视口 PNG 截图（隔离保存于 /tmp）</span>
        </label>
        <div class="keel-actions">
          <button type="button" class="keel-btn" id="keel-repick-btn">重选</button>
          <button type="button" class="keel-btn" id="keel-cancel-btn">退出 (Esc)</button>
          <button type="button" class="keel-btn keel-btn-primary" id="keel-send-btn">发送到 Agent</button>
        </div>
        <div class="keel-error" id="keel-error-msg"></div>
      </div>
      <div class="keel-toast" id="keel-toast"></div>
    `;

    highlightBox = shadowRoot.getElementById('keel-highlight');
    hudBadge = shadowRoot.getElementById('keel-hud');
    composerPanel = shadowRoot.getElementById('keel-composer');
    toastBanner = shadowRoot.getElementById('keel-toast');

    shadowRoot.getElementById('keel-cancel-btn').addEventListener('click', () => {
      stopDesignMode();
    });
    shadowRoot.getElementById('keel-repick-btn').addEventListener('click', () => {
      lockedElement = null;
      composerPanel.style.display = 'none';
      shadowRoot.getElementById('keel-error-msg').style.display = 'none';
    });
    shadowRoot.getElementById('keel-send-btn').addEventListener('click', () => {
      void submitSelectedElement();
    });

    document.documentElement.appendChild(rootHost);
  }

  function isKeelOwnNode(node) {
    if (!node) return false;
    if (node === rootHost) return true;
    if (node.closest && node.closest('[data-keel-design-ui="true"]')) return true;
    return false;
  }

  function formatElementLabel(el) {
    const tag = String(el.tagName || 'div').toLowerCase();
    const firstClass =
      el.classList && el.classList.length > 0
        ? Array.from(el.classList)
            .filter((c) => !c.startsWith('keel-design-'))
            .slice(0, 2)
            .map((c) => `.${c}`)
            .join('')
        : '';
    const rect = el.getBoundingClientRect();
    return {
      title: `${tag}${firstClass}`,
      size: `${Math.round(rect.width)}×${Math.round(rect.height)}`,
      rect,
    };
  }

  function renderHighlightFor(el) {
    if (!el || !highlightBox || !hudBadge) return;
    const { title, size, rect } = formatElementLabel(el);
    if (rect.width <= 0 && rect.height <= 0) return;

    highlightBox.style.display = 'block';
    highlightBox.style.left = `${rect.left}px`;
    highlightBox.style.top = `${rect.top}px`;
    highlightBox.style.width = `${rect.width}px`;
    highlightBox.style.height = `${rect.height}px`;

    hudBadge.style.display = 'block';
    hudBadge.innerHTML = '';
    const mainSpan = document.createElement('span');
    mainSpan.textContent = `${title} · ${size}`;
    const subSpan = document.createElement('span');
    subSpan.className = 'keel-hud-sub';
    subSpan.textContent = lockedElement ? '已锁定' : '点击锁定 · Esc 退出';
    hudBadge.appendChild(mainSpan);
    hudBadge.appendChild(subSpan);

    const hudTop = rect.top >= 32 ? rect.top - 28 : Math.min(window.innerHeight - 30, rect.bottom + 6);
    const hudLeft = Math.max(8, Math.min(window.innerWidth - 260, rect.left));
    hudBadge.style.top = `${hudTop}px`;
    hudBadge.style.left = `${hudLeft}px`;
  }

  function handleMouseMove(e) {
    if (!active || lockedElement) return;
    const target = document.elementFromPoint(e.clientX, e.clientY);
    if (!target || isKeelOwnNode(target) || target === document.documentElement) {
      return;
    }
    hoveredElement = target;
    renderHighlightFor(target);
  }

  function handleClick(e) {
    if (!active) return;
    const path = typeof e.composedPath === 'function' ? e.composedPath() : [];
    if (path.some((n) => n === rootHost || n === composerPanel)) {
      return;
    }
    e.preventDefault();
    e.stopPropagation();

    const target = hoveredElement || document.elementFromPoint(e.clientX, e.clientY);
    if (!target || isKeelOwnNode(target)) return;

    lockedElement = target;
    renderHighlightFor(target);

    const selector = globalThis.KeelInspector.buildUniqueSelector(target);
    const { size } = formatElementLabel(target);
    shadowRoot.getElementById('keel-wt-badge').textContent = currentWorktreeLabel || currentWorktreeId;
    shadowRoot.getElementById('keel-selector-box').textContent = `${selector} (${size})`;
    shadowRoot.getElementById('keel-error-msg').style.display = 'none';
    composerPanel.style.display = 'block';
    shadowRoot.getElementById('keel-note-input').focus();
  }

  function handleKeyDown(e) {
    if (!active) return;
    if (e.key === 'Escape') {
      e.preventDefault();
      e.stopPropagation();
      stopDesignMode();
    }
  }

  async function submitSelectedElement() {
    if (!lockedElement) return;
    const sendBtn = shadowRoot.getElementById('keel-send-btn');
    const noteEl = shadowRoot.getElementById('keel-note-input');
    const shotToggle = shadowRoot.getElementById('keel-shot-toggle');
    const errEl = shadowRoot.getElementById('keel-error-msg');

    sendBtn.disabled = true;
    errEl.style.display = 'none';

    const el = lockedElement;
    const rect = el.getBoundingClientRect();
    const computed = globalThis.KeelInspector.pickKeyComputedStyles(getComputedStyle(el));
    const selector = globalThis.KeelInspector.buildUniqueSelector(el);
    const htmlSnippet = globalThis.KeelInspector.sanitizeHtmlSnippet(el.outerHTML || '', 1500);
    const textPreview = String(el.innerText || el.textContent || '')
      .replace(/\s+/g, ' ')
      .trim()
      .slice(0, 200);

    const includeScreenshot = Boolean(shotToggle.checked);
    // 截屏前短暂隐藏浮层面板，避免遮挡页面内容
    if (includeScreenshot) {
      composerPanel.style.display = 'none';
      hudBadge.style.display = 'none';
      await new Promise((r) => setTimeout(r, 60));
    }

    try {
      const resp = await chrome.runtime.sendMessage({
        type: 'KEEL_SEND_DESIGN_CONTEXT',
        includeScreenshot,
        payload: {
          worktree_id: currentWorktreeId,
          page_url: window.location.href,
          selector,
          tag_name: String(el.tagName || '').toLowerCase(),
          text_preview: textPreview,
          rect: {
            x: rect.left,
            y: rect.top,
            width: rect.width,
            height: rect.height,
          },
          computed_styles: computed,
          html_snippet: htmlSnippet,
          user_note: noteEl.value.trim(),
        },
      });

      if (!resp || !resp.ok) {
        throw new Error(resp?.error || '发送失败');
      }

      // 成功后显示短暂完成提示并彻底清理 DOM 与监听器
      stopDesignMode(true, `已注入 Keel Agent (${resp.result?.session_id || 'ok'})`);
    } catch (err) {
      composerPanel.style.display = 'block';
      errEl.textContent = err instanceof Error ? err.message : String(err);
      errEl.style.display = 'block';
      sendBtn.disabled = false;
    }
  }

  function startDesignMode(worktreeId, worktreeLabel) {
    currentWorktreeId = worktreeId || '';
    currentWorktreeLabel = worktreeLabel || worktreeId || '';
    lockedElement = null;
    hoveredElement = null;
    active = true;

    ensureOverlayUi();
    composerPanel.style.display = 'none';
    highlightBox.style.display = 'none';
    hudBadge.style.display = 'none';
    toastBanner.style.display = 'none';

    document.addEventListener('mousemove', handleMouseMove, true);
    document.addEventListener('click', handleClick, true);
    document.addEventListener('keydown', handleKeyDown, true);
  }

  function stopDesignMode(showSuccessToast = false, toastText = '') {
    active = false;
    lockedElement = null;
    hoveredElement = null;

    document.removeEventListener('mousemove', handleMouseMove, true);
    document.removeEventListener('click', handleClick, true);
    document.removeEventListener('keydown', handleKeyDown, true);

    if (highlightBox) highlightBox.style.display = 'none';
    if (hudBadge) hudBadge.style.display = 'none';
    if (composerPanel) composerPanel.style.display = 'none';

    if (showSuccessToast && toastBanner) {
      toastBanner.textContent = toastText;
      toastBanner.style.display = 'block';
      setTimeout(() => {
        if (rootHost && rootHost.parentNode) {
          rootHost.parentNode.removeChild(rootHost);
        }
        rootHost = null;
        shadowRoot = null;
      }, 2200);
      return;
    }

    if (rootHost && rootHost.parentNode) {
      rootHost.parentNode.removeChild(rootHost);
    }
    rootHost = null;
    shadowRoot = null;
  }

  chrome.runtime.onMessage.addListener((message) => {
    if (message && message.type === 'KEEL_START_DESIGN_MODE') {
      startDesignMode(message.worktreeId, message.worktreeLabel);
    }
  });
})();
