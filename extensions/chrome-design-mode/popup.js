// Keel Design Mode 扩展弹窗逻辑：配对配置、Worktree 同步与按需激活页面拾取

const STORAGE_KEYS = {
  addr: 'keel_gateway_addr',
  token: 'keel_pairing_token',
  worktreeId: 'keel_selected_worktree_id',
};

const addrInput = document.getElementById('gateway-addr');
const tokenInput = document.getElementById('pairing-token');
const connectBtn = document.getElementById('connect-btn');
const wtSelect = document.getElementById('worktree-select');
const pickBtn = document.getElementById('pick-btn');
const statusPill = document.getElementById('status-pill');
const feedbackEl = document.getElementById('feedback');

function setFeedback(message, tone = 'ok') {
  if (!message) {
    feedbackEl.hidden = true;
    feedbackEl.textContent = '';
    feedbackEl.className = 'feedback';
    return;
  }
  feedbackEl.hidden = false;
  feedbackEl.textContent = message;
  feedbackEl.className = `feedback ${tone}`;
}

function setConnectedState(connected) {
  statusPill.textContent = connected ? '已认证' : '未连接';
  statusPill.className = connected ? 'status-pill connected' : 'status-pill';
}

function populateWorktrees(items, preferredId) {
  wtSelect.innerHTML = '';
  const active = (items || []).filter((item) => item?.worktree?.status !== 'archived');

  if (active.length === 0) {
    const opt = document.createElement('option');
    opt.value = '';
    opt.textContent = '当前没有活跃 Worktree';
    wtSelect.appendChild(opt);
    wtSelect.disabled = true;
    pickBtn.disabled = true;
    return;
  }

  for (const item of active) {
    const wt = item.worktree;
    const sess = item.session;
    const opt = document.createElement('option');
    opt.value = wt.id;
    const agentLabel = sess ? `${sess.agent_kind}·${sess.state}` : '无会话';
    opt.textContent = `${wt.branch} (${wt.name} · ${agentLabel})`;
    opt.dataset.label = wt.branch || wt.name;
    wtSelect.appendChild(opt);
  }

  if (preferredId && active.some((i) => i.worktree.id === preferredId)) {
    wtSelect.value = preferredId;
  }

  wtSelect.disabled = false;
  pickBtn.disabled = !wtSelect.value;
}

async function fetchWorktreesAndSave() {
  const addr = addrInput.value.trim();
  const token = tokenInput.value.trim();
  if (!addr || !token) {
    setFeedback('请先输入监听地址（如 127.0.0.1:52100）和 64 位配对 Token。', 'error');
    return;
  }

  connectBtn.disabled = true;
  setFeedback('');

  try {
    const resp = await chrome.runtime.sendMessage({
      type: 'KEEL_FETCH_WORKTREES',
      addr,
      token,
    });
    if (!resp || !resp.ok) {
      throw new Error(resp?.error || '无法连接到 Keel Extension Gateway');
    }

    const stored = await chrome.storage.local.get([STORAGE_KEYS.worktreeId]);
    await chrome.storage.local.set({
      [STORAGE_KEYS.addr]: addr,
      [STORAGE_KEYS.token]: token,
    });

    populateWorktrees(resp.worktrees, stored[STORAGE_KEYS.worktreeId]);
    setConnectedState(true);
    setFeedback(`已同步 ${resp.worktrees.length} 个 Worktree（WebSocket 已自动关闭）。`, 'ok');
  } catch (err) {
    setConnectedState(false);
    setFeedback(err instanceof Error ? err.message : String(err), 'error');
  } finally {
    connectBtn.disabled = false;
  }
}

wtSelect.addEventListener('change', async () => {
  pickBtn.disabled = !wtSelect.value;
  if (wtSelect.value) {
    await chrome.storage.local.set({ [STORAGE_KEYS.worktreeId]: wtSelect.value });
  }
});

connectBtn.addEventListener('click', () => {
  void fetchWorktreesAndSave();
});

pickBtn.addEventListener('click', async () => {
  const worktreeId = wtSelect.value;
  if (!worktreeId) {
    setFeedback('请先选择一个目标 Worktree。', 'error');
    return;
  }

  const selectedOpt = wtSelect.options[wtSelect.selectedIndex];
  const worktreeLabel = selectedOpt?.dataset?.label || worktreeId;
  await chrome.storage.local.set({
    [STORAGE_KEYS.addr]: addrInput.value.trim(),
    [STORAGE_KEYS.token]: tokenInput.value.trim(),
    [STORAGE_KEYS.worktreeId]: worktreeId,
  });

  try {
    const [tab] = await chrome.tabs.query({ active: true, currentWindow: true });
    if (!tab?.id) {
      throw new Error('未找到当前活动标签页');
    }
    if (tab.url && /^(chrome|edge|about|chrome-extension):/i.test(tab.url)) {
      throw new Error('浏览器内置页面不支持注入 Design Mode，请在普通网页标签页中使用');
    }

    const resp = await chrome.runtime.sendMessage({
      type: 'KEEL_ACTIVATE_PICKER',
      tabId: tab.id,
      worktreeId,
      worktreeLabel,
    });
    if (!resp || !resp.ok) {
      throw new Error(resp?.error || '激活页面拾取器失败');
    }
    window.close();
  } catch (err) {
    setFeedback(err instanceof Error ? err.message : String(err), 'error');
  }
});

async function bootstrap() {
  const stored = await chrome.storage.local.get([
    STORAGE_KEYS.addr,
    STORAGE_KEYS.token,
    STORAGE_KEYS.worktreeId,
  ]);
  if (stored[STORAGE_KEYS.addr]) {
    addrInput.value = stored[STORAGE_KEYS.addr];
  }
  if (stored[STORAGE_KEYS.token]) {
    tokenInput.value = stored[STORAGE_KEYS.token];
  }
  if (stored[STORAGE_KEYS.addr] && stored[STORAGE_KEYS.token]) {
    await fetchWorktreesAndSave();
  }
}

void bootstrap();
