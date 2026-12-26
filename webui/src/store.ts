import { reactive } from 'vue'

// 全局响应式状态，由 API 拉取 + WebSocket 事件更新。浏览器关闭后后台不受影响。
export const store = reactive({
  connected: false,
  status: {
    running: false,
    mode: 'global',
    current_node: null as string | null,
    current_node_name: null as string | null,
    traffic_up: 0,
    traffic_down: 0,
    up_rate: 0,
    down_rate: 0,
    active_connections: 0,
    node_count: 0,
    elevated: false,
    mem_mb: 0,
    system_proxy: false,
    enable_tun: false,
  },
  profile: {
    nodes: [] as any[],
    selected_node: null as string | null,
    selected_pool_id: null as string | null,
    node_pools: [] as any[],
    rules: [] as any[],
    mode: 'global',
  },
  config: {
    web_port: 9677,
    core_binary: '',
    data_dir: '',
    clash_api_port: 9090,
    proxy_port: 7890,
    api_secret: '',
    enable_tun: false,
    system_proxy: false,
    autostart: false,
    latency_test_url: 'https://www.gstatic.com/generate_204',
    latency_concurrency: 50,
    latency_timeout: 5000,
    tun_stack: 'gvisor',
    tun_mtu: 1500,
  },
  subscriptions: [] as any[],
  rules: [] as any[],
  // 日志条目结构: { ts, level, source, message }；上限 500，超过自动丢弃最旧。
  logs: [] as { ts: number; level: string; source: string; message: string }[],
  toast: '' as string,
  appVersion: '',
  // 订阅更新进度（由 WebSocket 的 subscription 事件实时写入）
  subProgress: {} as Record<string, { status: string; progress: number; message: string }>,
  // 日志过滤（'all' | 'info' | 'warn' | 'error'）
  logFilter: 'all' as 'all' | 'info' | 'warn' | 'error',
  // 首启添加订阅引导：每次进入管理面板，App.vue 在拿到真实订阅列表后置 true；
  // 仪表盘检测后立即消费（置回 false），避免重复弹。
  promptFirstRun: false,
})

export function updateProfile(profile: typeof store.profile) {
  const previous = new Map(store.profile.nodes.map((node) => [node.id, node]))
  const nodes = profile.nodes.map((node) => {
    const current = previous.get(node.id)
    if (!current) return node
    // 保留节点对象，让测速定时器和页面刷新继续指向同一份状态。
    for (const key of Object.keys(current)) {
      if (!(key in node) && key !== 'testing' && key !== '_testingTimer') delete current[key]
    }
    return Object.assign(current, node)
  })
  Object.assign(store.profile, profile, { nodes })
}

let toastTimer: any = null
export function toast(msg: string) {
  store.toast = msg
  if (toastTimer) clearTimeout(toastTimer)
  toastTimer = setTimeout(() => (store.toast = ''), 2500)
}
