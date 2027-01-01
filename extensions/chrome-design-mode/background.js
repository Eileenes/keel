// Keel Design Mode MV3 Service Worker（零常驻 WebSocket，仅在 RPC 调用瞬间建立连接并在完成后立即关闭）

importScripts('lib/inspector.js');

const STORAGE_KEYS = {
  addr: 'keel_gateway_addr',
  token: 'keel_pairing_token',
  worktreeId: 'keel_selected_worktree_id',
};

/**
 * 规范化网关地址（剥离 ws:// / http:// 前缀与末尾斜杠）
 * @param {string} rawAddr
 * @returns {string}
 */
function normalizeGatewayAddr(rawAddr) {
  const trimmed = String(rawAddr || '').trim();
  const stripped = trimmed
    .replace(/^wss?:\/\//i, '')
    .replace(/^https?:\/\//i, '')
    .replace(/\/.*$/, '');
  if (!/^(127\.0\.0\.1|localhost):\d{1,5}$/i.test(stripped)) {
    throw new Error('网关地址格式无效，请输入 127.0.0.1:<port>');
  }
  return stripped;
}

/**
 * 建立短期按需 WebSocket 连接、发送单条 JSON-RPC 2.0 请求并立即关闭连接
 * @param {string} addr
 * @param {string} token
 * @param {Record<string, any>} rpcRequest
 * @returns {Promise<any>}
 */
function callExtensionGatewayOnce(addr, token, rpcRequest) {
  const cleanAddr = normalizeGatewayAddr(addr);
  const cleanToken = String(token || '').trim();
  if (!cleanToken) {
    throw new Error('请先填写 64 位配对 Token');
  }

  const wsUrl = `ws://${cleanAddr}/?token=${encodeURIComponent(cleanToken)}`;

  return new Promise((resolve, reject) => {
    let settled = false;
    let ws;
    const timer = setTimeout(() => {
      if (!settled) {
        settled = true;
        try {
          ws?.close();
        } catch (_) {}
        reject(new Error('连接 Keel Extension Gateway 超时，请确认网关已开启'));
      }
    }, 10000);

    const finish = (ok, value) => {
      if (settled) return;
      settled = true;
      clearTimeout(timer);
      try {
        ws?.close();
      } catch (_) {}
      if (ok) resolve(value);
      else reject(value);
    };

    try {
      ws = new WebSocket(wsUrl);
    } catch (err) {
      finish(false, err instanceof Error ? err : new Error(String(err)));
      return;
    }

    ws.onopen = () => {
      try {
        ws.send(JSON.stringify(rpcRequest));
      } catch (err) {
        finish(false, err instanceof Error ? err : new Error(String(err)));
      }
    };

    ws.onmessage = (event) => {
      try {
        const msg = JSON.parse(String(event.data || ''));
        if (msg.id !== rpcRequest.id) return;
        if (msg.error) {
          finish(false, new Error(msg.error.message || `RPC 错误 (${msg.error.code})`));
          return;
        }
        finish(true, msg.result);
      } catch (err) {
        finish(false, new Error(`解析网关响应失败: ${err.message}`));
      }
    };

    ws.onerror = () => {
      finish(false, new Error('WebSocket 握手或通信失败（请核对监听地址、Token 与 Keel 网关状态）'));
    };

    ws.onclose = (ev) => {
      if (!settled) {
        finish(false, new Error(`网关连接已关闭 (code=${ev.code})`));
      }
    };
  });
}

chrome.runtime.onMessage.addListener((message, sender, sendResponse) => {
  if (!message || typeof message.type !== 'string') {
    return false;
  }

  if (message.type === 'KEEL_FETCH_WORKTREES') {
    (async () => {
      try {
        const req = {
          jsonrpc: '2.0',
          id: `ext-wt-${Date.now()}`,
          method: 'worktree.list',
          params: { include_archived: false },
        };
        const result = await callExtensionGatewayOnce(message.addr, message.token, req);
        sendResponse({ ok: true, worktrees: result?.worktrees || [] });
      } catch (err) {
        sendResponse({ ok: false, error: err instanceof Error ? err.message : String(err) });
      }
    })();
    return true;
  }

  if (message.type === 'KEEL_ACTIVATE_PICKER') {
    (async () => {
      try {
        const tabId = message.tabId;
        if (!tabId) {
          throw new Error('未找到当前活动标签页');
        }
        await chrome.scripting.executeScript({
          target: { tabId },
          files: ['lib/inspector.js', 'content.js'],
        });
        await chrome.tabs.sendMessage(tabId, {
          type: 'KEEL_START_DESIGN_MODE',
          worktreeId: message.worktreeId,
          worktreeLabel: message.worktreeLabel || message.worktreeId,
        });
        sendResponse({ ok: true });
      } catch (err) {
        sendResponse({ ok: false, error: err instanceof Error ? err.message : String(err) });
      }
    })();
    return true;
  }

  if (message.type === 'KEEL_SEND_DESIGN_CONTEXT') {
    (async () => {
      try {
        const saved = await chrome.storage.local.get([
          STORAGE_KEYS.addr,
          STORAGE_KEYS.token,
          STORAGE_KEYS.worktreeId,
        ]);
        const addr = message.addr || saved[STORAGE_KEYS.addr];
        const token = message.token || saved[STORAGE_KEYS.token];
        const worktreeId = message.payload?.worktree_id || saved[STORAGE_KEYS.worktreeId];

        if (!worktreeId) {
          throw new Error('未选择目标 Worktree，请先在 Keel 扩展弹窗中选择');
        }

        let screenshotDataUrl = null;
        if (message.includeScreenshot && sender?.tab?.windowId !== undefined) {
          screenshotDataUrl = await chrome.tabs.captureVisibleTab(sender.tab.windowId, {
            format: 'png',
          });
        }

        const fullPayload = {
          ...(message.payload || {}),
          worktree_id: worktreeId,
          screenshot_data_url: screenshotDataUrl,
        };
        const rpcReq = globalThis.KeelInspector.buildDesignRpcRequest(
          `ext-design-${Date.now()}`,
          fullPayload,
        );
        const result = await callExtensionGatewayOnce(addr, token, rpcReq);
        sendResponse({ ok: true, result });
      } catch (err) {
        sendResponse({ ok: false, error: err instanceof Error ? err.message : String(err) });
      }
    })();
    return true;
  }

  return false;
});
