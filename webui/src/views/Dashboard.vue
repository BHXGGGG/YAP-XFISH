<script setup lang="ts">
import { computed, ref, watch } from 'vue'
import { store, toast } from '../store'
import { api } from '../api'
import { markTesting, clearTesting, testingCount } from '../latency'
import Modal from '../components/Modal.vue'
import AddSubscriptionForm from '../components/AddSubscriptionForm.vue'
import DashboardTop from '../components/DashboardTop.vue'

const modes = [['rule', '规则'], ['global', '全局'], ['direct', '直连']]

async function setMode(mode: string) {
  if (store.profile.mode === mode) return
  try { await api.setMode(mode); toast('已切换模式') } catch (e: any) { toast(e.message) }
}

const PROTOCOL_META: Record<string, { label: string; color: string }> = {
  shadowsocks: { label: 'SS',     color: '#0ea5e9' },
  ss:          { label: 'SS',     color: '#0ea5e9' },
  vmess:       { label: 'VMess',  color: '#a855f7' },
  vless:       { label: 'VLESS',  color: '#ec4899' },
  trojan:      { label: 'Trojan', color: '#f97316' },
  hysteria2:   { label: 'Hy2',    color: '#22c55e' },
  hysteria:    { label: 'Hy2',    color: '#22c55e' },
  tuic:        { label: 'TUIC',   color: '#14b8a6' },
  socks:       { label: 'SOCKS',  color: '#64748b' },
  socks5:      { label: 'SOCKS',  color: '#64748b' },
  http:        { label: 'HTTP',   color: '#64748b' },
  https:       { label: 'HTTP',   color: '#64748b' },
  wireguard:   { label: 'WG',     color: '#3b82f6' },
  ssh:         { label: 'SSH',    color: '#737373' },
}
function protocolMeta(kind: string) {
  return PROTOCOL_META[kind] || { label: kind || '?', color: '#64748b' }
}

const visibleNodes = computed(() => {
  const enabled = new Set(
    store.subscriptions.filter((s: any) => s.enabled).map((s: any) => s.id)
  )
  return store.profile.nodes.filter(
    (n: any) => n.subscription_id == null || enabled.has(n.subscription_id)
  )
})

const activePool = computed(() =>
  store.profile.node_pools.find((pool: any) => pool.id === store.profile.selected_pool_id),
)

function nodeLabel(id: string | null | undefined): string {
  if (!id) return '—'
  return store.profile.nodes.find((node: any) => node.id === id)?.name || id
}

/* ---------- 订阅 tab：≥ 2 个启用订阅时显示，用于按订阅切换节点 ---------- */
// tab id 取值：
//   '__all__'           → 全部节点（默认）
//   '__manual__'        → 仅手动节点（无 subscription_id）
//   '<subscription id>' → 该订阅内的节点
const activeSubTab = ref<string>('__all__')

// 仅在启用订阅 ≥ 2 时显示 tab 行；≤ 1 时直接展示全部节点，避免噪声。
const showSubTabs = computed(() => {
  const enabledSubs = (store.subscriptions || []).filter((s: any) => s.enabled)
  return enabledSubs.length >= 2
})

// 仅在确实存在手动节点（profile.nodes 里 subscription_id 为空）时显示 "手动" tab
const hasManualNodes = computed(() =>
  store.profile.nodes.some((n: any) => n.subscription_id == null),
)

// 构建 tab 列表：全部 + 启用订阅（按名）+ 手动（条件）
const subTabs = computed(() => {
  const enabled = (store.subscriptions || []).filter((s: any) => s.enabled)
  const tabs: { id: string; label: string }[] = [{ id: '__all__', label: '全部' }]
  for (const s of enabled) {
    tabs.push({ id: s.id, label: s.name })
  }
  if (hasManualNodes.value) {
    tabs.push({ id: '__manual__', label: '手动' })
  }
  return tabs
})

// 当前 tab 在 enabled 订阅被关掉时回落到「全部」
watch(showSubTabs, (v) => {
  if (!v) {
    activeSubTab.value = '__all__'
  } else if (
    activeSubTab.value !== '__all__' &&
    activeSubTab.value !== '__manual__' &&
    !store.subscriptions.some((s: any) => s.id === activeSubTab.value && s.enabled)
  ) {
    activeSubTab.value = '__all__'
  }
})

const sortByLatency = ref(false)
const query = ref('')

function norm(s: string) {
  return (s || '').toString().toLowerCase()
}

// 按当前 tab 过滤后再走搜索/排序。
const tabFilteredNodes = computed(() => {
  const tab = activeSubTab.value
  if (tab === '__all__') return visibleNodes.value
  if (tab === '__manual__') {
    return visibleNodes.value.filter((n: any) => n.subscription_id == null)
  }
  return visibleNodes.value.filter((n: any) => n.subscription_id === tab)
})

const displayedNodes = computed(() => {
  const base = tabFilteredNodes.value
  const q = norm(query.value).trim()
  const filtered = q
    ? base.filter((n: any) => {
        const hay = norm(n.name) + '|' + norm(n.server) + '|' + norm(n.type)
        return hay.includes(q)
      })
    : base
  // 未按延迟排序时，当前选中节点排第一，省得在长列表里找
  if (!sortByLatency.value) {
    const i = filtered.findIndex((n: any) => n.id === store.profile.selected_node)
    return i > 0 ? [filtered[i], ...filtered.slice(0, i), ...filtered.slice(i + 1)] : filtered
  }
  return [...filtered].sort((a: any, b: any) => {
    const rank = (n: any) =>
      n.latency_status === 'ok' ? 0 : n.latency_status === 'timeout' ? 1 : 2
    const ra = rank(a), rb = rank(b)
    if (ra !== rb) return ra - rb
    const la = a.latency == null ? Infinity : a.latency
    const lb = b.latency == null ? Infinity : b.latency
    return la - lb
  })
})

async function sel(id: string) {
  if (id === store.profile.selected_node && !store.profile.selected_pool_id) return
  const leavingPool = !!store.profile.selected_pool_id
  try {
    await api.selectNode(id)
    toast(leavingPool ? '已退出节点池，改用此节点' : '已选择节点')
  } catch (e: any) { toast(e.message) }
}
async function testAll() {
  // 在 tab 上下文里："测试全部延迟" 实际指「当前 tab 全部节点」。
  // tab = 全部 时 = 全订阅节点；切到具体订阅时 = 仅该订阅。
  const targets = tabFilteredNodes.value.filter((n: any) => !n.testing)
  if (!targets.length) return
  markTesting(targets)
  // 测全部延迟时自动按延迟排序，方便用户即时看到结果排名
  sortByLatency.value = true
  try {
    await api.testAllLatency(targets.map((n: any) => n.id))
    toast('已开始测速（结果实时刷新）')
  } catch (e: any) {
    clearTesting(targets)
    toast(e.message)
  }
}
async function testOne(id: string, ev?: Event) {
  if (ev) ev.stopPropagation()
  const n = visibleNodes.value.find((x: any) => x.id === id)
  if (!n || n.testing) return
  markTesting([n])
  try { await api.testNodeLatency(id) } catch (e: any) { clearTesting([n]); toast(e.message) }
}

const emit = defineEmits<{ (e: 'navigate', tab: string): void }>()

async function toggleConfigFlag(key: 'system_proxy' | 'enable_tun', value: boolean) {
  // TUN 开启且未提权 → 弹提权引导弹窗
  if (key === 'enable_tun' && value === true && !store.status.elevated) {
    // 提权引导：先把 enable_tun=true 持久化（写盘不需要管理员权限）
    // 这样提权后的新实例启动时会读到 enable_tun=true 并自动启用 TUN，
    // 避免"提权后还要再回来手动开一次"。
    try {
      const next = { ...store.config, [key]: value }
      const updated = await api.updateConfig(next as any)
      Object.assign(store.config, updated)
    } catch (e: any) {
      toast(e.message || '保存设置失败，请重试')
      return
    }
    showElevateDialog.value = true
    return
  }
  try {
    const next = { ...store.config, [key]: value }
    const updated = await api.updateConfig(next as any)
    Object.assign(store.config, updated)
    if (key === 'system_proxy') {
      store.status.system_proxy = value
      toast(value ? '已开启系统代理' : '已关闭系统代理')
    } else {
      store.status.enable_tun = value
      toast(value ? '已开启 TUN' : '已关闭 TUN')
    }
  } catch (e: any) { toast(e.message) }
}

/* ---------- TUN 提权引导 ---------- */
const showElevateDialog = ref(false)
function onElevateConfirm() {
  showElevateDialog.value = false
  api.adminElevate().then(() => {
    toast('正在以管理员身份重新启动…')
  }).catch((e: any) => {
    toast('提权失败: ' + e.message)
  })
}
function onElevateCancel() {
  showElevateDialog.value = false
}

/* ---------- 首次进入引导：未配置订阅时弹出添加订阅小窗 ---------- */
const showAddDialog = ref(false)
const LS_KEY = 'yap-xfish.add-dialog.dismissed.v1'

function openAddDialog() { showAddDialog.value = true }
function closeAddDialog() {
  showAddDialog.value = false
  store.promptFirstRun = false
  try { localStorage.setItem(LS_KEY, String(Date.now())) } catch {}
}

function onAdded(payload: { id: string; name: string }) {
  // 添加成功后关闭弹窗，列表由 WebSocket 实时推送
  showAddDialog.value = false
  store.promptFirstRun = false
  try { localStorage.setItem(LS_KEY, String(Date.now())) } catch {}
  toast(`已添加：${payload.name}`)
}

// 监听 App.vue 真正拿到后端订阅数据后设置的首启提示信号
watch(() => store.promptFirstRun, (v) => {
  if (v && store.subscriptions && store.subscriptions.length === 0) {
    showAddDialog.value = true
  } else if (v && store.subscriptions && store.subscriptions.length > 0) {
    // 已有订阅：直接把信号消费掉，不弹
    store.promptFirstRun = false
  }
}, { immediate: true })

// 订阅列表从空变非空（例如后台 refreshAll 完成、或用户刚添加了第一条）→ 立刻关闭弹窗
watch(() => store.subscriptions?.length ?? 0, (n) => {
  if (n > 0 && showAddDialog.value) {
    showAddDialog.value = false
    store.promptFirstRun = false
  }
})
</script>

<template>
  <section>
    <header class="dashboard-head">
      <h2>仪表盘</h2>
      <div class="mode-buttons" role="group" aria-label="出站模式">
        <button v-for="[key, label] in modes" :key="key"
                :class="{ active: store.profile.mode === key }"
                :aria-pressed="store.profile.mode === key" @click="setMode(key)">
          {{ label }}
        </button>
      </div>
    </header>

    <DashboardTop
      @toggle="toggleConfigFlag"
      @navigate="(tab: string) => emit('navigate', tab)"
    />

    <div v-if="activePool" class="pool-state" role="status">
      <div class="pool-state-copy">
        <strong>节点池：{{ activePool.name }}</strong>
        <span>
          首选 {{ nodeLabel(activePool.preferred_node_id) }} ·
          {{ store.profile.mode === 'direct'
            ? '当前为直连模式，节点池暂不参与转发'
            : store.status.running
              ? `当前使用 ${store.status.current_node_name || '正在读取…'}`
              : '代理核心启动后自动切换' }}
        </span>
      </div>
      <button class="quiet" @click="emit('navigate', 'node-pools')">管理节点池</button>
    </div>

    <!-- 节点区：标题 + 搜索框 + 两按钮 同一行 -->
    <div class="section-head">
      <h3 style="margin:0">节点</h3>
      <input
        v-model="query"
        class="node-search"
        type="text"
        placeholder="搜索节点（名称 / 服务器 / 协议）"
        aria-label="搜索节点"
      />
      <div class="row-inline">
        <button :class="{ active: sortByLatency }"
                @click="sortByLatency = !sortByLatency">按延迟排序</button>
        <button :class="{ primary: testingCount > 0 }" :aria-busy="testingCount > 0" @click="testAll">测试全部延迟</button>
        <span v-if="testingCount" class="meta-testing" role="status">剩余 {{ testingCount }} 个节点测速中</span>
      </div>
    </div>

    <!-- 订阅切换 tab：仅在启用订阅 ≥ 2 时显示 -->
    <div v-if="showSubTabs" class="sub-tabs" role="tablist" aria-label="按订阅切换节点">
      <button
        v-for="t in subTabs"
        :key="t.id"
        role="tab"
        :aria-selected="activeSubTab === t.id"
        :class="{ active: activeSubTab === t.id }"
        @click="activeSubTab = t.id"
      >{{ t.label }}</button>
    </div>

    <div v-if="!visibleNodes.length" class="empty">
      暂无节点。
      <button class="link-btn" @click="openAddDialog">立即添加订阅</button>
      ，或在「订阅」页中维护。
    </div>
    <div v-else-if="!displayedNodes.length" class="empty">
      没有匹配的节点：<b>{{ query }}</b>
    </div>

    <div class="nodes-grid">
      <div
        v-for="n in displayedNodes"
        :key="n.id"
        class="node-card"
        :class="{ sel: store.profile.selected_pool_id && store.profile.mode !== 'direct' ? n.id === store.status.current_node : n.id === store.profile.selected_node, testing: n.testing }"
        role="button" tabindex="0"
        :title="store.profile.selected_pool_id && store.profile.mode !== 'direct'
          ? n.id === store.status.current_node ? '节点池当前使用节点' : '点击后退出节点池并选择此节点'
          : n.id === store.profile.selected_node ? '当前节点' : '点击选择此节点'"
        @click="sel(n.id)"
        @keydown.enter.prevent="sel(n.id)"
        @keydown.space.prevent="sel(n.id)"
      >
        <div class="card-head">
          <span class="proto-tag" :style="{ background: protocolMeta(n.type).color }">
            {{ protocolMeta(n.type).label }}
          </span>
          <span class="node-name" :title="n.name">{{ n.name }}</span>
          <button class="icon-btn"
                  :class="{ spinning: n.testing }"
                  :disabled="n.testing"
                  title="测速" aria-label="测速"
                  @click="testOne(n.id, $event)">⚡</button>
        </div>
        <div class="card-server" :title="n.server + ':' + n.port">
          {{ n.server }}:{{ n.port }}
        </div>
        <div class="card-latency">
          <template v-if="n.testing"><span class="meta-testing">● 测速中…</span></template>
          <template v-else-if="n.latency_status === 'ok' && n.latency != null">
            <b :class="{ good: n.latency < 200, mid: n.latency >= 200 && n.latency < 500, bad: n.latency >= 500 }">
              {{ n.latency }} ms
            </b>
          </template>
          <span v-else-if="n.latency_status === 'timeout'" class="meta-timeout">不可达</span>
          <span v-else class="meta-untested">未测速</span>
        </div>
      </div>
    </div>

    <div class="log-hint">
      💡 实时日志请前往 <a href="#" @click.prevent="emit('navigate', 'logs')">日志</a> 页查看。
    </div>

    <Modal :open="showAddDialog" title="添加你的第一个订阅" subtitle="首次使用只需要一个链接，剩下都自动" icon="+" :width="520" @close="closeAddDialog">
      <AddSubscriptionForm
        @added="onAdded"
        @cancel="closeAddDialog"
      />
    </Modal>

    <Modal :open="showElevateDialog" title="需要管理员权限" subtitle="TUN 模式需要管理员权限才能创建虚拟网卡" icon="⚡" :width="440" @close="onElevateCancel">
      <div class="elevate-body">
         <p>当前未以管理员身份运行，启用 TUN 后 Mihomo 无法创建虚拟网卡。</p>
        <p>是否立即<strong>以管理员身份重新启动</strong> YAP-XFISH？重启后自动启用 TUN。</p>
        <div class="elevate-actions">
          <button class="primary elevate-btn" @click="onElevateConfirm">以管理员身份运行</button>
          <button @click="onElevateCancel">取消</button>
        </div>
      </div>
    </Modal>
  </section>
</template>

<style scoped>
.dashboard-head { display: flex; align-items: center; flex-wrap: wrap; gap: 16px; margin-bottom: 12px; }
.dashboard-head h2 { margin: 0; }
.mode-buttons { display: flex; gap: 4px; padding: 3px; border: 1px solid var(--border); border-radius: 9px; background: var(--panel); }
.mode-buttons button { padding: 5px 14px; border: 0; border-radius: 6px; font-size: 12px; }
.mode-buttons button:focus-visible { outline: 2px solid var(--primary); outline-offset: 2px; }
.pool-state { display: flex; align-items: center; justify-content: space-between; gap: 10px; margin: 0 0 12px; padding: 9px 12px; border: 1px solid var(--border); border-radius: 8px; background: var(--panel); }
.pool-state-copy { display: flex; flex-direction: column; gap: 3px; min-width: 0; }
.pool-state-copy strong { font-size: 12px; }
.pool-state-copy span { color: #6b7280; font-size: 11px; }
.pool-state button { flex-shrink: 0; padding: 5px 10px; }

.section-head {
  display: flex; align-items: center;
  margin: 8px 0 8px; gap: 8px; flex-wrap: wrap;
}
.node-search {
  flex: 1 1 220px;
  min-width: 160px;
  max-width: 360px;
  padding: 4px 10px;
  font-size: 13px;
  border: 1px solid var(--border);
  border-radius: 6px;
  background: #fff;
}
.node-search:focus {
  outline: none;
  border-color: #93c5fd;
  box-shadow: 0 0 0 2px rgba(147, 197, 253, 0.35);
}
.row-inline { display: flex; align-items: center; gap: 6px; flex-wrap: wrap; }
.row-inline button { padding: 4px 10px; font-size: 12px; }
.row-inline button.active { background: var(--primary); color: #fff; }

.empty {
  padding: 16px; color: #9ca3af; text-align: center;
  background: var(--panel); border-radius: var(--radius); border: 1px dashed var(--border);
}

.nodes-grid { display: grid; grid-template-columns: repeat(4, minmax(0, 1fr)); gap: 10px; }
@media (max-width: 1280px) { .nodes-grid { grid-template-columns: repeat(3, minmax(0, 1fr)); } }
@media (max-width: 900px)  { .nodes-grid { grid-template-columns: repeat(2, minmax(0, 1fr)); } }
@media (max-width: 560px)  { .nodes-grid { grid-template-columns: 1fr; } }

/* 订阅切换 tab：横向 chip 行，仅在多订阅时显示 */
.sub-tabs {
  display: flex;
  gap: 6px;
  margin: 0 0 10px;
  flex-wrap: wrap;
}
.sub-tabs button {
  padding: 4px 12px;
  font-size: 12px;
  border: 1px solid var(--border);
  border-radius: 999px;
  background: #fff;
  color: #374151;
  cursor: pointer;
  max-width: 200px;
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
  transition: background .15s, border-color .15s, color .15s;
}
.sub-tabs button:hover { background: #eff6ff; border-color: #93c5fd; color: #1d4ed8; }
.sub-tabs button.active {
  background: var(--primary);
  color: #fff;
  border-color: var(--primary);
}

.node-card {
  background: var(--panel); border: 1px solid var(--border); border-radius: var(--radius);
  padding: 10px 12px; display: flex; flex-direction: column; gap: 4px; min-width: 0;
  transition: border-color .15s, box-shadow .15s, background .15s; cursor: pointer; user-select: none;
}
.node-card:hover  { border-color: #93c5fd; }
.node-card.sel    { border-color: var(--primary); box-shadow: 0 0 0 1px var(--primary) inset; }
.node-card.testing{ border-color: #93c5fd; background: #eff6ff; }

.card-head { display: flex; align-items: center; gap: 6px; min-width: 0; }
.node-name {
  font-size: 13px; font-weight: 600; white-space: nowrap;
  overflow: hidden; text-overflow: ellipsis; min-width: 0; flex: 1;
}
.card-server { font-size: 11px; color: #6b7280; white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
.card-latency { font-size: 12px; min-height: 18px; }

.icon-btn {
  flex-shrink: 0; width: 28px; height: 28px; padding: 0;
  border: 1px solid var(--border); border-radius: 6px; background: #fff;
  font-size: 14px; line-height: 1; cursor: pointer;
  display: inline-flex; align-items: center; justify-content: center; color: #2563eb;
}
.icon-btn:hover:not(:disabled) { background: #eff6ff; border-color: #93c5fd; }
.icon-btn:disabled { opacity: .55; cursor: not-allowed; }
.icon-btn.spinning { animation: pulse 1s ease-in-out infinite; }
@keyframes pulse {
  0%, 100% { opacity: 1; transform: scale(1); }
  50%      { opacity: .55; transform: scale(.92); }
}

.proto-tag {
  display: inline-block; padding: 1px 7px; border-radius: 3px;
  font-size: 10px; font-weight: 700; color: #fff; letter-spacing: .4px; flex-shrink: 0;
}

.good { color: #16a34a; font-weight: 700; }
.mid  { color: #f59e0b; font-weight: 700; }
.bad  { color: #dc2626; font-weight: 700; }
.meta-timeout  { color: #dc2626; }
.meta-untested { color: #9ca3af; }
.meta-testing  { color: #2563eb; }

.log-hint {
  margin-top: 14px;
  padding: 10px 12px;
  background: var(--panel);
  border: 1px dashed var(--border);
  border-radius: var(--radius);
  font-size: 13px;
  color: #4b5563;
}
.log-hint a { color: var(--primary); text-decoration: none; }
.log-hint a:hover { text-decoration: underline; }

.link-btn {
  border: 0; background: transparent; padding: 0; cursor: pointer;
  color: var(--primary); font: inherit; text-decoration: underline;
}
.link-btn:hover { color: #1d4ed8; }

.elevate-body { padding: 4px 0; }
.elevate-body p { margin: 8px 0; line-height: 1.6; color: #374151; font-size: 14px; }
.elevate-actions { display: flex; gap: 10px; margin-top: 18px; justify-content: flex-end; }
.elevate-btn {
  background: linear-gradient(180deg, #3b82f6 0%, #2563eb 100%);
  border: 1px solid #1d4ed8; color: #fff; padding: 8px 18px;
  border-radius: 8px; font-weight: 600;
  box-shadow: 0 4px 12px rgba(37, 99, 235, 0.25);
}
</style>
