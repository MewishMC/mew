<script setup>
import { ref, computed, watch, onMounted } from 'vue'
import {
  CheckBedrockPack,
  CheckInstalledBedrockPack,
  FixBedrockPack,
  FixInstalledBedrockPack,
  GetPackListWithInfo,
  OpenFolder
} from '../../../wailsjs/go/main/App'

const props = defineProps({ active: Boolean })
const emit = defineEmits(['navigate'])

const packs = ref([])
const checking = ref(false)
const fixing = ref(false)
const result = ref(null)
const fixed = ref(null)
const source = ref(null)
const fileName = ref('')
const dropZone = ref(null)

function popup(title, text, icon) {
  if (typeof Swal === 'undefined') return
  Swal.mixin({
    customClass: { popup: 'swal-custom-popup', confirmButton: 'custom-confirm-btn' },
    buttonsStyling: false
  }).fire({ title, text, icon, confirmButtonText: 'OK' })
}

function errText(err) {
  if (!err) return 'Something went wrong.'
  return err.message ? err.message : String(err)
}

function sizeText(bytes) {
  const n = Number(bytes) || 0
  if (n < 1024) return n + ' B'
  if (n < 1024 * 1024) return (n / 1024).toFixed(1) + ' KB'
  return (n / 1024 / 1024).toFixed(2) + ' MB'
}

const errors = computed(() => (result.value?.issues || []).filter(i => i.level === 'error').length)
const warns = computed(() => (result.value?.issues || []).filter(i => i.level === 'warn').length)

const badgeText = computed(() => {
  if (!result.value) return ''
  if (result.value.kind === 'broken') return 'Not a pack'
  if (result.value.kind === 'java') return 'Java pack'
  if (result.value.kind === 'bundle') return 'Several packs'
  if (result.value.clean) return 'Looks fine'
  const n = errors.value + warns.value
  if (!result.value.fixable) return n + (n === 1 ? ' problem' : ' problems')
  return n + (n === 1 ? ' thing to fix' : ' things to fix')
})

const badgeClass = computed(() => {
  if (!result.value) return ''
  return result.value.kind !== 'ok' || !result.value.clean ? 'pc-badge-bad' : 'pc-badge-good'
})

const summary = computed(() => {
  if (!result.value) return ''
  if (result.value.kind === 'java') return 'Bedrock cannot read a Java pack. Port it first, then check the .mcpack that comes out.'
  if (result.value.kind === 'bundle') return 'Unzip it once, then drop the single pack you want to check.'
  if (result.value.kind === 'broken') return 'MEW could not read this file at all.'
  if (result.value.clean) return 'Nothing wrong that we can find.'
  if (errors.value === 1) return 'One problem stops the pack from working.'
  if (errors.value > 1) return errors.value + ' problems stop the pack from working.'
  return 'The pack should load. The rest is worth knowing about.'
})

const issueCount = computed(() => (result.value?.issues || []).length)

function levelIcon(level) {
  if (level === 'error') return 'fa-circle-xmark'
  if (level === 'warn') return 'fa-triangle-exclamation'
  return 'fa-circle-info'
}

function isActive(p) {
  return source.value && source.value.kind === 'installed' && source.value.name === p.dirName
}

async function loadPacks() {
  try {
    packs.value = (await GetPackListWithInfo()) || []
  } catch (e) {
    packs.value = []
  }
}

function reset() {
  result.value = null
  fixed.value = null
}

async function checkFile(selected) {
  if (!selected || checking.value || fixing.value) return
  if (/\.rar$/i.test(selected.name)) {
    popup('Unzip it first', 'Pack Check reads .mcpack and .zip files. Extract the .rar and drop the pack that comes out.', 'info')
    return
  }
  fileName.value = selected.name
  source.value = { kind: 'file', file: selected }
  reset()
  checking.value = true
  try {
    const bytes = new Uint8Array(await selected.arrayBuffer())
    result.value = await CheckBedrockPack(Array.from(bytes), selected.name)
  } catch (err) {
    console.error('[PackCheck] CheckBedrockPack error:', err)
    popup('Could not read the pack', errText(err), 'error')
  } finally {
    checking.value = false
  }
}

async function checkInstalled(p) {
  if (checking.value || fixing.value) return
  fileName.value = p.name
  source.value = { kind: 'installed', name: p.dirName }
  reset()
  checking.value = true
  try {
    result.value = await CheckInstalledBedrockPack(p.dirName)
  } catch (err) {
    console.error('[PackCheck] CheckInstalledBedrockPack error:', err)
    popup('Could not read the pack', errText(err), 'error')
  } finally {
    checking.value = false
  }
}

async function runFix() {
  if (!source.value || fixing.value) return
  const src = source.value
  fixing.value = true
  fixed.value = null
  try {
    let out
    if (src.kind === 'file') {
      const bytes = new Uint8Array(await src.file.arrayBuffer())
      out = await FixBedrockPack(Array.from(bytes), src.file.name)
    } else {
      out = await FixInstalledBedrockPack(src.name)
    }
    // A check that started mid-fix would own the panel; do not attach this
    // report to a different pack.
    if (source.value === src) fixed.value = out
  } catch (err) {
    console.error('[PackCheck] fix error:', err)
    popup('Could not fix the pack', errText(err), 'error')
  } finally {
    fixing.value = false
  }
}

function openOutput() {
  if (!fixed.value || !fixed.value.outputPath) return
  try {
    OpenFolder(fixed.value.outputPath.replace(/[\\/][^\\/]+$/, ''))
  } catch (e) {
    console.error('[PackCheck] OpenFolder error:', e)
  }
}

function onDrop(e) {
  e.preventDefault()
  dropZone.value?.classList.remove('drag-over')
  const dropped = e.dataTransfer?.files?.[0]
  if (dropped) checkFile(dropped)
}

function onDragOver(e) {
  e.preventDefault()
  dropZone.value?.classList.add('drag-over')
}

function onDragLeave() {
  dropZone.value?.classList.remove('drag-over')
}

function onFileChange(e) {
  const picked = e.target.files?.[0]
  if (picked) checkFile(picked)
  e.target.value = ''
}

watch(() => props.active, (active) => {
  if (active) loadPacks()
})

onMounted(() => {
  if (props.active) loadPacks()
})
</script>

<template>
  <div class="page pc-page">
    <div class="pc-shell">
      <h2 class="card-title"><i class="fa fa-clipboard-check"></i> Pack Check</h2>
      <p class="pc-desc">Drop a Bedrock pack to see why it is not working. MEW reads it here on your computer, and your file is never changed.</p>

      <div class="pc-body">
        <div class="pc-left">
          <label ref="dropZone" class="pc-drop"
                 @drop="onDrop" @dragover="onDragOver" @dragleave="onDragLeave">
            <input type="file" accept=".mcpack,.zip,.mcaddon" class="pc-hidden" @change="onFileChange" />
            <template v-if="checking">
              <i class="fa fa-spinner fa-spin pc-drop-icon"></i>
              <span class="pc-drop-main">Reading {{ fileName }}...</span>
            </template>
            <template v-else>
              <i class="fa fa-cloud-arrow-up pc-drop-icon"></i>
              <span class="pc-drop-main">Drop a .mcpack here</span>
              <span class="pc-drop-sub">or click to browse</span>
            </template>
          </label>

          <div class="pc-list-head">Or check one you have installed</div>
          <div class="pc-list">
            <div v-if="!packs.length" class="pc-list-empty">No installed packs found.</div>
            <button v-for="p in packs" :key="p.dirName" class="pc-pack-row" :class="{ active: isActive(p) }" @click="checkInstalled(p)">
              <img v-if="p.iconURI" :src="p.iconURI" class="pc-pack-row-icon" alt="" />
              <div v-else class="pc-pack-row-icon pc-ph"><i class="fa fa-box"></i></div>
              <span class="pc-pack-row-name">{{ p.name }}</span>
            </button>
          </div>
        </div>

        <div class="pc-right">
          <div v-if="checking" class="pc-empty">
            <i class="fa fa-spinner fa-spin"></i>
            <p>Reading the pack...</p>
          </div>

          <div v-else-if="!result" class="pc-empty">
            <i class="fa fa-clipboard-check"></i>
            <p>Pick a pack to see why it is not working.</p>
            <span>Nothing is uploaded anywhere. The pack is read on this computer.</span>
          </div>

          <div v-else class="pc-result">
            <div class="pc-pack">
              <img v-if="result.icon" :src="result.icon" class="pc-pack-icon" alt="" />
              <div v-else class="pc-pack-icon pc-ph"><i class="fa fa-box"></i></div>
              <div class="pc-pack-info">
                <div class="pc-pack-name">{{ result.name }}</div>
                <div class="pc-pack-meta">
                  <span class="pc-pack-file" :title="result.fileName">{{ result.fileName }}</span>
                  <span>{{ result.files }} file{{ result.files === 1 ? '' : 's' }}</span>
                  <span>{{ sizeText(result.size) }}</span>
                  <span v-if="result.version">pack v{{ result.version }}</span>
                  <span v-if="result.minEngine">needs {{ result.minEngine }}+</span>
                </div>
              </div>
              <span class="pc-badge" :class="badgeClass">{{ badgeText }}</span>
            </div>

            <p class="pc-summary">{{ summary }}</p>

            <div v-if="issueCount" class="pc-issues">
              <div v-for="(it, i) in result.issues" :key="i" class="pc-issue" :class="'pc-issue-' + it.level">
                <i class="fa pc-issue-icon" :class="levelIcon(it.level)"></i>
                <div class="pc-issue-body">
                  <div class="pc-issue-title">
                    {{ it.title }}
                    <span v-if="it.count > 1" class="pc-issue-count">{{ it.count }}</span>
                  </div>
                  <p class="pc-issue-detail">{{ it.detail }}</p>
                  <p v-if="it.fixable" class="pc-issue-fix"><strong>Fix:</strong> {{ it.fixNote }}</p>
                  <p v-else-if="it.level !== 'info'" class="pc-issue-canfix">Fix cannot change this one for you.</p>
                  <div v-if="it.paths && it.paths.length" class="pc-issue-paths">
                    <code v-for="p in it.paths" :key="p" :title="p">{{ p }}</code>
                  </div>
                </div>
              </div>
            </div>

            <div v-if="result.kind === 'java'" class="pc-actions">
              <button class="pc-btn pc-btn-primary" @click="emit('navigate', 'packporter')">
                <i class="fa fa-arrow-right"></i> Open Pack Porter
              </button>
            </div>

            <template v-else-if="result.fixable > 0">
              <div class="pc-actions">
                <button class="pc-btn pc-btn-primary" :disabled="fixing" @click="runFix">
                  <i class="fa" :class="fixing ? 'fa-spinner fa-spin' : 'fa-wrench'"></i>
                  {{ fixing ? 'Fixing...' : 'Fix and save a copy' }}
                </button>
              </div>
              <p class="pc-action-note">Fix makes the changes listed above, saves a new .mcpack to your output folder, and leaves the pack you dropped alone.</p>
            </template>

            <div v-if="fixed" class="pc-done">
              <div class="pc-done-head"><i class="fa fa-circle-check"></i> Fixed copy saved</div>
              <div class="pc-done-path">{{ fixed.outputPath }}</div>

              <div class="pc-done-sub">What the fix did</div>
              <ul class="pc-done-list">
                <li v-for="(c, i) in fixed.changes" :key="i">{{ c }}</li>
              </ul>

              <div class="pc-done-sub">What is left</div>
              <p v-if="fixed.clean" class="pc-done-clean">Nothing. The fixed pack is clean.</p>
              <ul v-else class="pc-done-list">
                <li v-for="(it, i) in fixed.left" :key="i">{{ it.title }}</li>
              </ul>

              <button class="pc-btn" @click="openOutput"><i class="fa fa-folder-open"></i> Open output folder</button>
            </div>
          </div>
        </div>
      </div>
    </div>
  </div>
</template>

<style scoped>
.pc-page {
  padding: 1.25rem 1rem;
  display: flex;
  flex-direction: column;
  align-items: center;
}

.pc-shell {
  display: flex;
  flex-direction: column;
  flex: 1;
  min-height: 0;
  width: 100%;
  max-width: 1080px;
  padding: 1.5rem;
}

.pc-desc {
  font-size: 0.8rem;
  color: var(--text-desc);
  line-height: 1.5;
  margin-bottom: 1rem;
}

.pc-body {
  display: flex;
  gap: 1rem;
  flex: 1;
  min-height: 0;
}

/* Left: the drop zone and the installed packs ---------------------------- */
.pc-left {
  width: 262px;
  flex-shrink: 0;
  display: flex;
  flex-direction: column;
  gap: 0.5rem;
  min-height: 0;
}

.pc-drop {
  flex-shrink: 0;
  display: flex;
  flex-direction: column;
  align-items: center;
  justify-content: center;
  gap: 0.25rem;
  min-height: 108px;
  padding: 1rem 0.75rem;
  border: 2px dashed var(--border-strong);
  border-radius: 8px;
  background: var(--bg-input);
  text-align: center;
  cursor: pointer;
  transition: border-color 0.15s, background 0.15s;
}

.pc-drop:hover,
.pc-drop.drag-over {
  border-color: var(--accent);
  background: var(--accent-glow);
}

.pc-drop-icon {
  font-size: 1.35rem;
  color: var(--accent);
}

.pc-drop-main {
  font-size: 0.78rem;
  color: var(--text-secondary);
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  max-width: 100%;
}

.pc-drop-sub {
  font-size: 0.7rem;
  color: var(--text-dim);
}

.pc-list-head {
  font-size: 0.66rem;
  font-weight: 600;
  letter-spacing: 0.6px;
  text-transform: uppercase;
  color: var(--text-faint);
  padding: 0.2rem 0.2rem 0;
}

.pc-list {
  flex: 1;
  min-height: 0;
  overflow-y: auto;
  display: flex;
  flex-direction: column;
  gap: 1px;
  padding-right: 2px;
}

.pc-list-empty {
  font-size: 0.74rem;
  color: var(--text-dim);
  padding: 0.4rem 0.2rem;
}

.pc-pack-row {
  display: flex;
  align-items: center;
  gap: 0.5rem;
  padding: 0.35rem 0.45rem;
  background: transparent !important;
  border: 1px solid transparent !important;
  border-radius: 8px !important;
  box-shadow: none !important;
  color: var(--text-muted);
  font-family: var(--font-body) !important;
  font-size: 0.78rem !important;
  letter-spacing: 0 !important;
  text-transform: none !important;
  text-align: left;
  cursor: pointer;
}

.pc-pack-row:hover {
  background: var(--bg-hover-1) !important;
  color: var(--text-secondary);
}

.pc-pack-row.active {
  background: var(--accent-soft) !important;
  border-color: var(--accent-border) !important;
  color: var(--accent-light);
}

.pc-pack-row-icon {
  width: 26px;
  height: 26px;
  flex-shrink: 0;
  border-radius: 6px;
  border: 1px solid var(--border-subtle);
  object-fit: cover;
}

.pc-ph {
  display: flex;
  align-items: center;
  justify-content: center;
  background: var(--bg-hover-1);
  color: var(--text-dim);
  font-size: 0.7rem;
}

.pc-pack-row-name {
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

/* Right: what we found ---------------------------------------------------- */
.pc-right {
  flex: 1;
  min-width: 0;
  overflow-y: auto;
  border: 1px solid var(--border-subtle);
  border-radius: 12px;
  background: var(--bg-input);
  padding: 1rem 1.1rem;
}

.pc-empty {
  height: 100%;
  display: flex;
  flex-direction: column;
  align-items: center;
  justify-content: center;
  gap: 0.5rem;
  text-align: center;
}

.pc-empty .fa {
  font-size: 2rem;
  color: var(--text-dim);
}

.pc-empty p {
  font-size: 0.85rem;
  color: var(--text-muted);
}

.pc-empty span {
  font-size: 0.72rem;
  color: var(--text-faint);
  max-width: 320px;
  line-height: 1.5;
}

.pc-pack {
  display: flex;
  align-items: center;
  gap: 0.75rem;
  padding-bottom: 0.9rem;
  border-bottom: 1px solid var(--border-subtle);
}

.pc-pack-icon {
  width: 52px;
  height: 52px;
  flex-shrink: 0;
  border-radius: 8px;
  border: 1px solid var(--border-subtle);
  object-fit: cover;
}

.pc-pack-info {
  flex: 1;
  min-width: 0;
}

.pc-pack-name {
  font-size: 0.95rem;
  font-weight: 700;
  color: var(--text-primary);
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.pc-pack-meta {
  display: flex;
  flex-wrap: wrap;
  gap: 0.15rem 0.6rem;
  margin-top: 0.2rem;
  font-size: 0.7rem;
  color: var(--text-dim);
}

.pc-pack-file {
  max-width: 220px;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.pc-badge {
  flex-shrink: 0;
  font-size: 0.68rem;
  font-weight: 700;
  padding: 0.15rem 0.55rem;
  border-radius: 999px;
  border: 1px solid;
  white-space: nowrap;
}

.pc-badge-good {
  color: #22c55e;
  background: rgba(34, 197, 94, 0.12);
  border-color: rgba(34, 197, 94, 0.45);
}

.pc-badge-bad {
  color: #ef4444;
  background: rgba(239, 68, 68, 0.12);
  border-color: rgba(239, 68, 68, 0.45);
}

.pc-summary {
  font-size: 0.82rem;
  color: var(--text-secondary);
  margin: 0.8rem 0;
  line-height: 1.5;
}

.pc-issues {
  display: flex;
  flex-direction: column;
  gap: 0.5rem;
}

.pc-issue {
  display: flex;
  gap: 0.6rem;
  padding: 0.6rem 0.7rem;
  border-radius: 8px;
  background: var(--bg-hover-1);
  border-left: 3px solid var(--border-medium);
}

.pc-issue-error { border-left-color: #ef4444; }
.pc-issue-warn { border-left-color: #f0a020; }
.pc-issue-info { border-left-color: var(--border-strong); }

.pc-issue-icon {
  font-size: 0.8rem;
  margin-top: 0.2rem;
  flex-shrink: 0;
}

.pc-issue-error .pc-issue-icon { color: #ef4444; }
.pc-issue-warn .pc-issue-icon { color: #f0a020; }
.pc-issue-info .pc-issue-icon { color: var(--text-dim); }

.pc-issue-body {
  min-width: 0;
}

.pc-issue-title {
  display: flex;
  align-items: center;
  gap: 0.4rem;
  font-size: 0.8rem;
  font-weight: 700;
  color: var(--text-primary);
}

.pc-issue-count {
  font-size: 0.64rem;
  font-weight: 600;
  color: var(--text-dim);
  background: var(--bg-input);
  border-radius: 999px;
  padding: 0.02rem 0.4rem;
}

.pc-issue-detail {
  font-size: 0.75rem;
  color: var(--text-muted);
  line-height: 1.45;
  margin-top: 0.15rem;
}

.pc-issue-fix {
  font-size: 0.72rem;
  color: var(--accent-light);
  line-height: 1.45;
  margin-top: 0.25rem;
}

.pc-issue-canfix {
  font-size: 0.7rem;
  color: var(--text-faint);
  margin-top: 0.25rem;
}

.pc-issue-paths {
  display: flex;
  flex-wrap: wrap;
  gap: 0.25rem;
  margin-top: 0.35rem;
}

.pc-issue-paths code {
  font-size: 0.66rem;
  color: var(--text-dim);
  background: var(--bg-input);
  border-radius: 4px;
  padding: 0.05rem 0.35rem;
  max-width: 100%;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.pc-actions {
  display: flex;
  gap: 0.5rem;
  margin-top: 1rem;
}

.pc-action-note {
  font-size: 0.7rem;
  color: var(--text-faint);
  line-height: 1.5;
  margin-top: 0.45rem;
}

.pc-done {
  margin-top: 1rem;
  padding: 0.8rem 0.9rem;
  border: 1px solid var(--accent-border);
  border-radius: 10px;
  background: var(--accent-glow);
}

.pc-done-head {
  display: flex;
  align-items: center;
  gap: 0.45rem;
  font-size: 0.82rem;
  font-weight: 700;
  color: var(--accent-light);
}

.pc-done-path {
  font-size: 0.68rem;
  color: var(--text-muted);
  word-break: break-all;
  margin-top: 0.3rem;
}

.pc-done-sub {
  font-size: 0.66rem;
  font-weight: 700;
  letter-spacing: 0.6px;
  text-transform: uppercase;
  color: var(--text-secondary);
  margin-top: 0.65rem;
}

.pc-done-list {
  margin-top: 0.3rem;
  padding-left: 1.1rem;
  list-style: disc;
  font-size: 0.74rem;
  color: var(--text-muted);
  line-height: 1.55;
}

.pc-done-clean {
  font-size: 0.74rem;
  color: #22c55e;
  margin-top: 0.25rem;
}

.pc-done .pc-btn {
  margin-top: 0.75rem;
}

.pc-hidden {
  display: none;
}
</style>
