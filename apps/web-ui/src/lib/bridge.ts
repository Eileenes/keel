// Keel macOS WKWebView <-> Web UI 双向 JSON-RPC 2.0 桥接层
// - 在 WKWebView 宿主中通过 window.webkit.messageHandlers.keelBridge 发送消息，经 window.__keelReceive 接收响应与推送
// - 在独立浏览器环境中自动回落至高仿真本地 Mock 引擎（mockData.ts）

import { mockEngine } from './mockData';
import type {
  KeelEventMethod,
  NativeNavigateMessage,
  PermissionRequest,
  RpcErrorPayload,
} from './types';

interface PendingCall {
  resolve: (value: unknown) => void;
  reject: (reason: Error) => void;
  timer: number;
}

interface KeelMessageHandler {
  postMessage: (message: unknown) => void;
}

interface WebkitWindow extends Window {
  webkit?: {
    messageHandlers?: {
      keelBridge?: KeelMessageHandler;
    };
  };
  __keelReceive?: (rawPayload: unknown) => void;
}

export interface UiToastMessage {
  id: string;
  title: string;
  detail?: string;
  tone: 'info' | 'success' | 'warning' | 'error';
}

type EventListener = (method: KeelEventMethod, params: unknown) => void;
type NavigateListener = (msg: NativeNavigateMessage) => void;
type ToastListener = (toast: UiToastMessage) => void;

class KeelBridgeClient {
  private seq = 1;
  private pending = new Map<string, PendingCall>();
  private eventListeners = new Set<EventListener>();
  private navigateListeners = new Set<NavigateListener>();
  private toastListeners = new Set<ToastListener>();
  public readonly isMockMode: boolean;

  constructor() {
    const win = window as WebkitWindow;
    const nativeHandler = win.webkit?.messageHandlers?.keelBridge;
    this.isMockMode = !nativeHandler;

    // 绑定供 Swift WKWebView evaluateJavaScript 调用的全局接收入口
    win.__keelReceive = (rawPayload: unknown) => {
      this.handleIncoming(rawPayload);
    };

    if (this.isMockMode) {
      mockEngine.setEventSink((method, params) => {
        this.eventListeners.forEach((fn) => fn(method, params));
      });
    }
  }

  /** 处理来自 Swift WKWebView 的 JSON-RPC 响应、服务端 Push 事件或原生导航指令 */
  private handleIncoming(rawPayload: unknown): void {
    let payload: Record<string, unknown>;
    if (typeof rawPayload === 'string') {
      try {
        payload = JSON.parse(rawPayload) as Record<string, unknown>;
      } catch {
        return;
      }
    } else if (rawPayload && typeof rawPayload === 'object') {
      payload = rawPayload as Record<string, unknown>;
    } else {
      return;
    }

    // 1. 原生壳触发的视图切换导航消息
    if (payload.type === 'navigate' && typeof payload.view === 'string') {
      const navMsg = payload as unknown as NativeNavigateMessage;
      this.navigateListeners.forEach((fn) => fn(navMsg));
      return;
    }

    // 2. JSON-RPC 请求响应匹配
    const id = payload.id;
    if (id !== undefined && id !== null) {
      const key = String(id);
      const pending = this.pending.get(key);
      if (pending) {
        this.pending.delete(key);
        window.clearTimeout(pending.timer);
        if (payload.error) {
          const err = payload.error as RpcErrorPayload;
          pending.reject(new Error(err.message || `RPC 错误 (${err.code})`));
        } else {
          pending.resolve(payload.result);
        }
        return;
      }
    }

    // 3. 服务端主动 Push 事件通知（method: "event.*"）
    if (typeof payload.method === 'string' && payload.method.startsWith('event.')) {
      const method = payload.method as KeelEventMethod;
      this.eventListeners.forEach((fn) => fn(method, payload.params));
    }
  }

  /** 发起 JSON-RPC 2.0 请求 */
  async call<TResult = unknown>(
    method: string,
    params?: Record<string, unknown>,
  ): Promise<TResult> {
    if (this.isMockMode) {
      return (await mockEngine.handleRpc(method, params)) as TResult;
    }

    const win = window as WebkitWindow;
    const handler = win.webkit?.messageHandlers?.keelBridge;
    if (!handler) {
      throw new Error('keelBridge 不可用，无法连接到原生宿主');
    }

    const id = `web-${this.seq++}`;
    return new Promise<TResult>((resolve, reject) => {
      const timer = window.setTimeout(() => {
        this.pending.delete(id);
        reject(new Error(`RPC 调用超时: ${method}`));
      }, 30000);

      this.pending.set(id, {
        resolve: (val) => resolve(val as TResult),
        reject,
        timer,
      });

      handler.postMessage({
        id,
        method,
        params: params ?? {},
      });
    });
  }

  /** 通知 macOS 原生壳聚焦到指定 Worktree 的终端面板 */
  focusTerminal(worktreeId: string, sessionId: string | null): void {
    const win = window as WebkitWindow;
    const handler = win.webkit?.messageHandlers?.keelBridge;
    if (handler) {
      handler.postMessage({
        id: '__ui_action__',
        method: 'ui.focus_terminal',
        params: {
          worktree_id: worktreeId,
          session_id: sessionId,
        },
      });
      return;
    }

    this.notifyToast({
      title: '演示模式：已请求聚焦原生终端',
      detail: `Worktree ${worktreeId}${sessionId ? ` · 会话 ${sessionId}` : ''}`,
      tone: 'info',
    });
  }

  /** 获取初始待审批权限请求（仅 Mock 模式预置，原生模式由 event.permission_requested 推送） */
  getInitialPendingPermissions(): PermissionRequest[] {
    return this.isMockMode ? mockEngine.getPendingPermissions() : [];
  }

  /** 发送前端内部 Toast 提示 */
  notifyToast(toast: Omit<UiToastMessage, 'id'>): void {
    const full: UiToastMessage = {
      ...toast,
      id: `toast-${Date.now()}-${Math.random().toString(36).slice(2, 6)}`,
    };
    this.toastListeners.forEach((fn) => fn(full));
  }

  /** 订阅服务端推送事件 */
  subscribeEvent(fn: EventListener): () => void {
    this.eventListeners.add(fn);
    return () => {
      this.eventListeners.delete(fn);
    };
  }

  /** 订阅原生壳视图导航指令 */
  subscribeNavigate(fn: NavigateListener): () => void {
    this.navigateListeners.add(fn);
    return () => {
      this.navigateListeners.delete(fn);
    };
  }

  /** 订阅前端 Toast 通知 */
  subscribeToast(fn: ToastListener): () => void {
    this.toastListeners.add(fn);
    return () => {
      this.toastListeners.delete(fn);
    };
  }
}

export const keelBridge = new KeelBridgeClient();
