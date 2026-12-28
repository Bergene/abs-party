<template>
  <dialog ref="dialog" class="settings" aria-labelledby="settings-title" @close="$emit('close')" @click.self="dialog.close()">
    <div class="content">
      <header>
        <h2 id="settings-title">Settings</h2>
        <button class="btn-close" aria-label="Close settings" @click="dialog.close()">✕</button>
      </header>

      <section class="group group-room">
        <h3>👥 Room <span class="scope">for everyone</span></h3>
        <p v-if="!isHost" class="note">Only the host can change these.</p>
        <label class="setting" :class="{ readonly: !isHost }">
          <input type="checkbox" :checked="room.host_only_controls" :disabled="!isHost"
                 @change="e => $emit('room', 'host_only_controls', e.target.checked)" />
          <span>Only host controls playback</span>
        </label>
        <label class="setting" :class="{ readonly: !isHost }">
          <input type="checkbox" :checked="room.pause_on_join_leave" :disabled="!isHost"
                 @change="e => $emit('room', 'pause_on_join_leave', e.target.checked)" />
          <span>Pause on join / leave</span>
        </label>
        <label class="setting" :class="{ readonly: !isHost }">
          <input type="checkbox" :checked="room.chapter_progress" :disabled="!isHost"
                 @change="e => $emit('room', 'chapter_progress', e.target.checked)" />
          <span>Progress bar shows the current chapter only</span>
        </label>
        <div class="skips" :class="{ readonly: !isHost }">
          <span>Skip</span>
          <label v-for="[key, name] in [['skip_back', 'back'], ['skip_forward', 'forward']]" :key="key">
            {{ name }}
            <input v-model="skips[key]" type="number" min="1" max="600" :disabled="!isHost" @change="setSkip(key)" /> s
          </label>
        </div>
      </section>

      <section class="group group-device">
        <h3>💻 This device <span class="scope">only for you</span></h3>
        <label class="setting">
          <input type="checkbox" :checked="device.showLog"
                 @change="e => $emit('device', 'showLog', e.target.checked)" />
          <span>Show the log at the bottom</span>
        </label>
        <label class="setting">
          <input type="checkbox" :checked="device.chapterLengths"
                 @change="e => $emit('device', 'chapterLengths', e.target.checked)" />
          <span>Chapter list shows how long chapters are, not where they start</span>
        </label>
        <label class="setting" :class="{ readonly: !wakeLockSupported }">
          <input type="checkbox" :checked="keepAwake" :disabled="!wakeLockSupported"
                 @change="e => $emit('keep-awake', e.target.checked)" />
          <span>Keep screen on<template v-if="!wakeLockSupported"> (not supported by this browser)</template></span>
        </label>
        <p v-if="behind !== null" class="note">
          Sync right now: {{ Math.abs(Math.round(behind * 1000)) }} ms {{ behind < 0 ? 'ahead of' : 'behind' }} the room
        </p>
        <p v-if="source" class="note">Audio: {{ SOURCES[source] }}</p>
        <div class="timing">
          <label for="audio-timing">Audio timing</label>
          <output for="audio-timing">{{ timing > 0 ? '+' : '' }}{{ timing }} ms</output>
          <input id="audio-timing" v-model.number="timing" type="range" min="-1000" max="1000" step="20"
                 @change="$emit('device', 'audioTiming', timing)" />
          <p class="note">
            Is your sound later than the others', for example over Bluetooth? Move this to the right until it
            matches, or to the left if it's early.
            <button v-if="timing !== 0" class="btn-reset" @click="timing = 0; $emit('device', 'audioTiming', 0)">Reset</button>
          </p>
        </div>
      </section>
      <p class="note">ABS Party {{ version }}, built {{ built }}</p>
    </div>
  </dialog>
</template>

<script setup>
import { onMounted, reactive, ref, watchEffect } from 'vue'

const props = defineProps({
  isHost: Boolean,
  room: { type: Object, required: true },
  device: { type: Object, required: true },
  keepAwake: Boolean,
  wakeLockSupported: Boolean,
  /** Seconds behind the room, null when not playing */
  behind: { type: Number, default: null },
  /** See useAbsPlayer */
  source: { type: String, default: null },
})
// Set by vite.config.js
const version = __APP_VERSION__
const built = new Date(__BUILD_TIME__).toLocaleString([], { dateStyle: 'medium', timeStyle: 'short' })
const SOURCES = {
  exact: 'corrected index from the party server',
  original: 'original file, checked and fine',
  unchecked: "original file, couldn't be checked, so it may drift",
}
const emit = defineEmits(['close', 'room', 'device', 'keep-awake'])

const dialog = ref(null)
// Follows the slider; applied when it's let go, as every change makes the audio jump
const timing = ref(props.device.audioTiming)

// What's being typed: bound to the room's values directly, any refresh would undo it
const skips = reactive({})
watchEffect(() => {
  skips.skip_back = props.room.skip_back
  skips.skip_forward = props.room.skip_forward
})
function setSkip(key) {
  skips[key] = Math.min(600, Math.max(1, Math.round(Number(skips[key])) || props.room[key]))
  emit('room', key, skips[key])
}

onMounted(() => dialog.value.showModal())
</script>

<style scoped>
.settings { margin: auto; padding: 0; width: min(440px, calc(100vw - 2rem)); max-height: calc(100dvh - 2rem); border: 1px solid #0f3460; border-radius: 12px; background: #16213e; color: #e0e0e0; }
.settings::backdrop { background: rgba(0, 0, 0, 0.6); }
.content { padding: 1.25rem; display: flex; flex-direction: column; gap: 1rem; }
header { display: flex; justify-content: space-between; align-items: center; }
h2 { margin: 0; font-size: 1.1rem; }
.btn-close { background: none; border: none; color: #aaa; font-size: 1.1rem; padding: 0.25rem 0.5rem; cursor: pointer; }
.group { padding: 0.9rem 1rem; border-radius: 8px; border-left: 4px solid; background: #101a33; display: flex; flex-direction: column; gap: 0.65rem; }
.group-room { border-color: #fdcb6e; }
.group-device { border-color: #6c5ce7; }
h3 { margin: 0; font-size: 0.95rem; }
.scope { margin-left: 0.35rem; font-weight: 400; font-size: 0.8rem; color: #999; }
.note { margin: 0; font-size: 0.8rem; line-height: 1.4; color: #999; }
.setting { display: flex; align-items: center; gap: 0.55rem; font-size: 0.9rem; cursor: pointer; }
.setting input { accent-color: #6c5ce7; margin: 0; flex-shrink: 0; }
.setting.readonly { color: #888; cursor: default; }
.skips { display: flex; flex-wrap: wrap; align-items: center; gap: 0.4rem 0.9rem; font-size: 0.9rem; }
.skips.readonly { color: #888; }
.skips input { width: 3.6rem; padding: 0.25rem 0.4rem; background: #0f3460; border: 1px solid #1a4a80; border-radius: 4px; color: inherit; font: inherit; }
.timing { display: grid; grid-template-columns: 1fr auto; gap: 0.4rem; font-size: 0.9rem; margin-top: 0.25rem; }
.timing output { color: #a29bfe; font-variant-numeric: tabular-nums; }
.timing input, .timing .note { grid-column: 1 / -1; }
.timing input { width: 100%; margin: 0; accent-color: #6c5ce7; }
.btn-reset { background: none; border: none; padding: 0; color: #a29bfe; font: inherit; text-decoration: underline; cursor: pointer; }
</style>
