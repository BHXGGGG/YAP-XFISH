<script setup lang="ts">
import { computed, ref } from 'vue'
import { api } from '../api'
import { store, toast } from '../store'

type NodePool = {
  id: string
  name: string
  node_ids: string[]
  preferred_node_id: string
}

const pools = computed(() => store.profile.node_pools as NodePool[])
const nodes = computed(() => store.profile.nodes as any[])
const editingId = ref<string | null>(null)
const name = ref('')
const nodeIds = ref<string[]>([])
const preferredNodeId = ref('')
const saving = ref(false)
const query = ref('')

function subName(subId: string | null | undefined): string {
  if (!subId) return '手动'
  return (store.subscriptions as any[]).find((s) => s.id === subId)?.name || '未知订阅'
}

function latencyText(node: any): string {
  if (node?.testing) return '测速中…'
  if (node?.latency_status === 'ok' && node?.latency != null) return `${node.latency} ms`
  if (node?.latency_status === 'timeout' || node?.latency_status === 'unreachable') return '不可达'
  return '未测速'
}

function latencyClass(node: any): string {
  if (node?.testing) return 'latency-testing'
  if (node?.latency_status === 'ok' && node?.latency != null) {
    if (node.latency < 200) return 'latency-good'
    if (node.latency < 500) return 'latency-mid'
    return 'latency-bad'
  }
  if (node?.latency_status === 'timeout' || node?.latency_status === 'unreachable') return 'latency-timeout'
  return 'latency-untested'
}

const filteredNodes = computed(() => {
  const q = query.value.trim().toLowerCase()
  if (!q) return nodes.value
  return nodes.value.filter((node) => {
    const hay = [node.name, node.type, node.server, String(node.port ?? ''), subName(node.subscription_id)]
      .filter(Boolean)
      .join(' ')
      .toLowerCase()
    return hay.includes(q)
  })
})

const selectedNodes = computed(() =>
  nodeIds.value
    .map((id) => nodes.value.find((node) => node.id === id))
    .filter(Boolean)
    .sort((a, b) => {
      if (a.id === preferredNodeId.value) return -1
      if (b.id === preferredNodeId.value) return 1
      return nodeIds.value.indexOf(a.id) - nodeIds.value.indexOf(b.id)
    }),
)
const canSave = computed(() =>
  name.value.trim().length > 0 &&
  nodeIds.value.length >= 2 &&
  nodeIds.value.includes(preferredNodeId.value) &&
  !saving.value,
)

const saveHint = computed(() => {
  if (!name.value.trim()) return '请填写节点池名称'
  if (nodeIds.value.length < 2) return `还需再选 ${2 - nodeIds.value.length} 个节点`
  if (!nodeIds.value.includes(preferredNodeId.value)) return '请选择首选节点'
  return ''
})

function resetForm() {
  editingId.value = null
  name.value = ''
  nodeIds.value = []
  preferredNodeId.value = ''
  query.value = ''
}

function editPool(pool: NodePool) {
  editingId.value = pool.id
  name.value = pool.name
  nodeIds.value = pool.node_ids.filter((id) => nodes.value.some((node) => node.id === id))
  preferredNodeId.value = pool.preferred_node_id
  if (!nodeIds.value.includes(preferredNodeId.value)) {
    preferredNodeId.value = nodeIds.value[0] || ''
  }
}

function toggleNode(id: string, event: Event) {
  const checked = (event.target as HTMLInputElement).checked
  if (checked && !nodeIds.value.includes(id)) {
    nodeIds.value = [...nodeIds.value, id]
    if (!preferredNodeId.value) preferredNodeId.value = id
    return
  }
  if (!checked) {
    nodeIds.value = nodeIds.value.filter((nodeId) => nodeId !== id)
    if (preferredNodeId.value === id) preferredNodeId.value = nodeIds.value[0] || ''
  }
}

function moveNode(index: number, offset: -1 | 1) {
  if (index === 0) return
  const next = index + offset
  if (next < 1 || next >= selectedNodes.value.length) return
  const reordered = selectedNodes.value.map((node) => node.id)
  ;[reordered[index], reordered[next]] = [reordered[next], reordered[index]]
  nodeIds.value = reordered
}

async function savePool() {
  if (!canSave.value) return
  saving.value = true
  const payload = {
    name: name.value.trim(),
    node_ids: [...nodeIds.value],
    preferred_node_id: preferredNodeId.value,
  }
  try {
    const saved = (editingId.value
      ? await api.updateNodePool(editingId.value, payload)
      : await api.createNodePool(payload)) as NodePool
    const index = pools.value.findIndex((pool) => pool.id === saved.id)
    if (index >= 0) pools.value.splice(index, 1, saved)
    else pools.value.push(saved)
    if (store.profile.selected_pool_id === saved.id) {
      store.profile.selected_node = saved.preferred_node_id
    }
    toast(editingId.value ? '节点池已保存' : '节点池已创建')
    resetForm()
  } catch (e: any) {
    toast(e.message || '保存节点池失败')
  } finally {
    saving.value = false
  }
}

async function activate(pool: NodePool) {
  try {
    await api.selectNodePool(pool.id)
    store.profile.selected_pool_id = pool.id
    store.profile.selected_node = pool.preferred_node_id
    toast(`已启用节点池「${pool.name}」`)
  } catch (e: any) {
    toast(e.message || '启用节点池失败')
  }
}

async function leavePool(pool: NodePool) {
  try {
    await api.selectNode(pool.preferred_node_id)
    store.profile.selected_pool_id = null
    store.profile.selected_node = pool.preferred_node_id
    toast('已退出节点池，改用首选节点')
  } catch (e: any) {
    toast(e.message || '切换节点失败')
  }
}

async function removePool(pool: NodePool) {
  if (!window.confirm(`删除节点池「${pool.name}」？`)) return
  try {
    await api.deleteNodePool(pool.id)
    const index = pools.value.findIndex((item) => item.id === pool.id)
    if (index >= 0) pools.value.splice(index, 1)
    if (store.profile.selected_pool_id === pool.id) store.profile.selected_pool_id = null
    if (editingId.value === pool.id) resetForm()
    toast('节点池已删除')
  } catch (e: any) {
    toast(e.message || '删除节点池失败')
  }
}

function nodeName(id: string): string {
  return nodes.value.find((node) => node.id === id)?.name || id
}

function orderedMembers(pool: NodePool) {
  const backupIds = pool.node_ids.filter((id) => id !== pool.preferred_node_id)
  const orderedIds = pool.node_ids.includes(pool.preferred_node_id)
    ? [pool.preferred_node_id, ...backupIds]
    : pool.node_ids
  return orderedIds.map((id) => {
    const node = nodes.value.find((n) => n.id === id)
    return {
      id,
      name: node?.name || id,
      sub: node ? subName(node.subscription_id) : '',
      latency: node ? latencyText(node) : '',
      latencyCls: node ? latencyClass(node) : 'latency-untested',
    }
  })
}

const activeNodeName = computed(() => {
  const id = store.status.current_node
  return id ? nodeName(id) : ''
})
</script>

<template>
  <section>
    <header class="page-head">
      <h2>节点池</h2>
    </header>
    <p class="hint">
      首选节点放在第一位；探测失败时 Mihomo 按备用顺序切换。每 30 秒检查一次，使用设置中的测试地址和超时。
      节点池作为全局 / 规则模式的默认出站；直连模式和明确指定单节点的规则保持原行为。
    </p>

    <div class="pool-layout">
      <form class="panel editor" @submit.prevent="savePool">
        <div class="panel-head">
          <h3>{{ editingId ? '编辑节点池' : '新建节点池' }}</h3>
          <button v-if="editingId" type="button" class="quiet" @click="resetForm">取消编辑</button>
        </div>

        <label class="field-label" for="pool-name">名称</label>
        <input id="pool-name" v-model="name" maxlength="60" placeholder="例如：日常线路" />

        <div class="picker-head">
          <h4>选择节点</h4>
          <span>已选 {{ nodeIds.length }} / {{ nodes.length }} · 至少 2 个</span>
        </div>
        <input
          v-model="query"
          class="node-search"
          type="text"
          placeholder="搜索节点（名称 / 订阅 / 服务器 / 协议）"
          aria-label="搜索节点"
        />
        <div v-if="!nodes.length" class="empty">请先添加并启用订阅。</div>
        <div v-else-if="!filteredNodes.length" class="empty">没有匹配的节点：<b>{{ query }}</b></div>
        <div v-else class="node-picker">
          <label v-for="node in filteredNodes" :key="node.id" class="node-option">
            <input
              type="checkbox"
              :checked="nodeIds.includes(node.id)"
              @change="toggleNode(node.id, $event)"
            />
            <span class="node-option-text">
              <span class="node-option-title">
                <strong>{{ node.name }}</strong>
                <span class="sub-tag">{{ subName(node.subscription_id) }}</span>
                <span class="latency-tag" :class="latencyClass(node)">{{ latencyText(node) }}</span>
              </span>
              <small>{{ node.type }} · {{ node.server }}:{{ node.port }}</small>
            </span>
          </label>
        </div>

        <div v-if="selectedNodes.length" class="order-section">
          <div class="picker-head">
            <h4>故障切换顺序</h4>
            <span>首选优先，其余按顺序</span>
          </div>
          <div v-for="(node, index) in selectedNodes" :key="node.id" class="order-row">
            <label class="preferred-choice">
              <input
                type="radio"
                :name="`preferred-${editingId || 'new'}`"
                :checked="preferredNodeId === node.id"
                @change="preferredNodeId = node.id"
              />
              <span class="order-index">{{ index + 1 }}</span>
              <span class="order-name-wrap">
                <strong>{{ node.name }}</strong>
                <small class="order-meta">{{ subName(node.subscription_id) }}</small>
              </span>
              <span class="latency-tag" :class="latencyClass(node)">{{ latencyText(node) }}</span>
              <span v-if="preferredNodeId === node.id" class="preferred-tag">首选</span>
            </label>
            <div class="order-actions">
              <button type="button" class="quiet icon-action" :disabled="index === 0" aria-label="上移" @click="moveNode(index, -1)">↑</button>
              <button type="button" class="quiet icon-action" :disabled="index === selectedNodes.length - 1" aria-label="下移" @click="moveNode(index, 1)">↓</button>
            </div>
          </div>
        </div>

        <button class="primary save-button" type="submit" :disabled="!canSave">
          {{ saving ? '正在保存…' : editingId ? '保存节点池' : '创建节点池' }}
        </button>
        <p v-if="!canSave && !saving" class="save-hint">{{ saveHint }}</p>
      </form>

      <div class="pool-list">
        <div v-if="!pools.length" class="panel empty-pools">
          <h3>还没有节点池</h3>
          <p>从左侧选择至少两个节点，就能设置首选节点和自动备用顺序。</p>
        </div>
        <article v-for="pool in pools" :key="pool.id" class="panel pool-card">
          <header class="pool-card-head">
            <div>
              <h3>{{ pool.name }}</h3>
              <span v-if="store.profile.selected_pool_id === pool.id" class="active-tag">正在使用</span>
            </div>
            <button type="button" class="quiet" @click="editPool(pool)">编辑</button>
          </header>

          <ol class="member-list">
            <li v-for="member in orderedMembers(pool)" :key="member.id">
              <span class="member-name">{{ member.name }}</span>
              <small v-if="member.sub" class="member-sub">{{ member.sub }}</small>
              <small class="member-latency" :class="member.latencyCls">{{ member.latency }}</small>
              <small v-if="member.id === pool.preferred_node_id" class="member-preferred">首选</small>
            </li>
          </ol>

          <p v-if="store.profile.selected_pool_id === pool.id" class="active-node" role="status">
            {{ store.profile.mode === 'direct'
              ? '当前为直连模式，节点池暂不参与转发'
              : store.status.running
                ? activeNodeName ? `当前自动使用：${activeNodeName}` : '正在读取当前节点…'
                : '节点池已选中，代理核心启动后开始自动切换' }}
          </p>

          <div class="pool-actions">
            <button
              v-if="store.profile.selected_pool_id !== pool.id"
              type="button"
              class="primary"
              @click="activate(pool)"
            >启用此节点池</button>
            <button v-else type="button" class="quiet" @click="leavePool(pool)">退出节点池</button>
            <button type="button" class="quiet danger-button" @click="removePool(pool)">删除</button>
          </div>
        </article>
      </div>
    </div>
  </section>
</template>

<style scoped>
.page-head { display: flex; align-items: center; margin-bottom: 8px; }
.page-head h2 { margin: 0; }
.hint { color: #6b7280; font-size: 12px; line-height: 1.6; margin: 0 0 14px; }
.pool-layout { display: grid; grid-template-columns: minmax(0, 1.05fr) minmax(0, 1fr); gap: 14px; align-items: start; }
.panel { background: var(--panel); border: 1px solid var(--border); border-radius: var(--radius); padding: 16px; }
.panel-head, .picker-head, .pool-card-head, .pool-actions { display: flex; align-items: center; justify-content: space-between; gap: 8px; }
.panel-head { margin-bottom: 14px; }
.panel h3, .panel-head h3 { font-size: 15px; margin: 0; }
.field-label { display: block; color: #6b7280; font-size: 12px; font-weight: 600; margin-bottom: 5px; }
input[type="text"], #pool-name { width: 100%; box-sizing: border-box; padding: 8px 10px; border: 1px solid var(--border-strong); border-radius: 8px; background: #fff; color: var(--text); font: inherit; }
#pool-name:focus, .node-search:focus { outline: none; border-color: #3b82f6; box-shadow: 0 0 0 3px rgba(59, 130, 246, .18); }
.picker-head { margin: 14px 0 7px; color: #6b7280; font-size: 11px; }
.picker-head h4 { margin: 0; color: var(--text); font-size: 12px; }
.node-search { margin-bottom: 8px; }
.node-picker { display: flex; flex-direction: column; max-height: 320px; overflow: auto; border: 1px solid var(--border); border-radius: 8px; }
.node-option { display: flex; gap: 9px; align-items: flex-start; padding: 8px 10px; cursor: pointer; }
.node-option + .node-option { border-top: 1px solid var(--border); }
.node-option:hover { background: #f8fafc; }
.node-option input, .preferred-choice input { margin-top: 3px; accent-color: var(--primary); flex-shrink: 0; }
.node-option-text { min-width: 0; display: flex; flex-direction: column; gap: 3px; flex: 1; }
.node-option-title { display: flex; align-items: center; gap: 6px; min-width: 0; flex-wrap: wrap; }
.node-option-title strong { font-size: 12px; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; max-width: 100%; }
.node-option-text small { color: #6b7280; font-size: 11px; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
.sub-tag { color: #475569; background: #f1f5f9; border-radius: 999px; font-size: 10px; padding: 2px 7px; white-space: nowrap; flex-shrink: 0; }
.latency-tag { font-size: 10px; padding: 2px 7px; border-radius: 999px; white-space: nowrap; flex-shrink: 0; background: #f3f4f6; color: #6b7280; }
.latency-good { color: #166534; background: #dcfce7; }
.latency-mid { color: #92400e; background: #fef3c7; }
.latency-bad { color: #991b1b; background: #fee2e2; }
.latency-timeout { color: #991b1b; background: #fee2e2; }
.latency-untested { color: #6b7280; background: #f3f4f6; }
.latency-testing { color: #1d4ed8; background: #dbeafe; }
.order-section { margin-top: 3px; }
.order-row { display: flex; justify-content: space-between; align-items: center; gap: 8px; min-height: 38px; padding: 4px 0; border-bottom: 1px solid var(--border); }
.preferred-choice { display: flex; align-items: center; gap: 8px; min-width: 0; cursor: pointer; flex: 1; flex-wrap: wrap; }
.order-name-wrap { display: flex; align-items: baseline; gap: 6px; min-width: 0; }
.order-name-wrap strong { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; font-size: 12px; }
.order-meta { color: #6b7280; font-size: 10px; white-space: nowrap; }
.order-index { color: #8a9099; font-size: 11px; width: 16px; flex-shrink: 0; }
.preferred-tag, .active-tag { color: #166534; background: #dcfce7; border-radius: 999px; font-size: 10px; font-weight: 600; padding: 2px 8px; white-space: nowrap; }
.order-actions { display: flex; gap: 4px; flex-shrink: 0; }
.quiet { border: 1px solid var(--border); border-radius: 8px; background: #fff; color: var(--text); padding: 5px 10px; cursor: pointer; }
.quiet:hover:not(:disabled) { color: var(--primary); border-color: var(--primary-tint); }
.quiet:disabled { opacity: .45; cursor: not-allowed; }
.icon-action { width: 28px; height: 26px; padding: 0; }
.save-button { margin-top: 14px; }
.save-hint { margin: 8px 0 0; color: #6b7280; font-size: 12px; }
.pool-list { display: flex; flex-direction: column; gap: 10px; }
.pool-card-head { align-items: flex-start; }
.pool-card-head > div { display: flex; align-items: center; gap: 8px; min-width: 0; flex-wrap: wrap; }
.member-list { margin: 12px 0; padding-left: 23px; color: var(--text); font-size: 12px; }
.member-list li { padding: 5px 0; }
.member-list li::marker { color: #8a9099; font-variant-numeric: tabular-nums; }
.member-name { margin-right: 6px; }
.member-sub { margin-left: 4px; color: #64748b; font-size: 10px; }
.member-latency { margin-left: 6px; font-size: 10px; padding: 1px 6px; border-radius: 999px; }
.member-preferred { margin-left: 7px; color: #166534; font-size: 10px; font-weight: 600; }
.active-node { margin: 8px 0 12px; padding: 8px 10px; background: #f8fafc; border-radius: 8px; color: #374151; font-size: 12px; }
.pool-actions { justify-content: flex-start; margin-top: 12px; }
.danger-button { margin-left: auto; }
.danger-button:hover:not(:disabled) { color: #991b1b; border-color: #dc2626; }
.empty { padding: 14px; color: #9ca3af; text-align: center; font-size: 12px; }
.empty-pools { color: #6b7280; }
.empty-pools h3 { color: var(--text); }
.empty-pools p { margin: 8px 0 0; font-size: 12px; line-height: 1.5; }
@media (max-width: 900px) { .pool-layout { grid-template-columns: 1fr; } }
</style>
