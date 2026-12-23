import { ref, onUnmounted } from 'vue'

const PING_INTERVAL_MS = 2000

export function useWebSocket(onMessage, onPong) {
  const connected = ref(false)
  let ws = null
  let closed = false
  let pingInterval = null
  let rtt = ref(0)
  let pendingPings = {}
  let pingId = 0

  function connect() {
    if (closed) return
    const protocol = location.protocol === 'https:' ? 'wss' : 'ws'
    ws = new WebSocket(`${protocol}://${location.host}/ws`)

    ws.onopen = () => {
      connected.value = true
      pendingPings = {}
      sendPing()
      pingInterval = setInterval(sendPing, PING_INTERVAL_MS)
    }

    ws.onclose = () => {
      connected.value = false
      clearInterval(pingInterval)
      // Reconnect after 3s, unless we left
      if (!closed) setTimeout(connect, 3000)
    }

    ws.onerror = () => ws.close()

    ws.onmessage = (evt) => {
      let msg
      try { msg = JSON.parse(evt.data) } catch { return }

      if (msg.type === 'pong') {
        const sent = pendingPings[msg.sent_at]
        if (sent !== undefined) {
          rtt.value = performance.now() - sent
          delete pendingPings[msg.sent_at]
          onPong?.({ position: msg.position, playing: msg.playing, rtt: rtt.value, sentAt: sent })
        }
        return
      }

      onMessage(msg)
    }
  }

  function send(obj) {
    if (ws && ws.readyState === WebSocket.OPEN) {
      ws.send(JSON.stringify(obj))
    }
  }

  function sendPing() {
    // The server only echoes `sent_at`, so any number that identifies the ping will do
    pendingPings[++pingId] = performance.now()
    send({ type: 'ping', sent_at: pingId })
  }

  function disconnect() {
    closed = true
    clearInterval(pingInterval)
    ws?.close()
  }

  onUnmounted(disconnect)

  return { connect, send, disconnect, connected, rtt }
}
