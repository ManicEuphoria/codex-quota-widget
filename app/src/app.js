// 号池额度浮窗前端：渲染、悬停形变、拖动晃水。窗口尺寸 / 位置 / 菜单 / 请求由 Rust 侧负责。
const { invoke } = window.__TAURI__.core;
const { listen } = window.__TAURI__.event;

const MARGIN = 14;                       // 与 style.css 的 --m 一致，留给阴影
const HOVER_MS = 1000, LEAVE_MS = 500;   // 悬停满 1 秒展开，离开满 0.5 秒收回（macOS 的离开计时在 Rust 侧）
const POLL_MS = 60_000, BACKOFF_MS = [60_000, 120_000, 300_000];
const SIX_HOURS = 6 * 3600_000;

const $ = (id) => document.getElementById(id);
const w = $("w"), pill = w.querySelector(".pill"), card = w.querySelector(".card");
const orb = w.querySelector(".orb"), liq = w.querySelector(".liq");

const state = {
  data: null, error: null, lastOk: 0, fails: 0, inflight: false, pollTimer: 0,
  open: false, want: false, pinned: false, hover: "outside",
};

// ---------- 时间格式 ----------
const WEEK = ["周日", "周一", "周二", "周三", "周四", "周五", "周六"];
const pad = (n) => String(n).padStart(2, "0");
const hm = (d) => `${pad(d.getHours())}:${pad(d.getMinutes())}`;
const dayDiff = (ts, now) => {
  const a = new Date(ts), b = new Date(now);
  return Math.round((new Date(a.getFullYear(), a.getMonth(), a.getDate()) - new Date(b.getFullYear(), b.getMonth(), b.getDate())) / 86400_000);
};
function dur(ms) {
  ms = Math.max(0, ms);
  const d = Math.floor(ms / 86400_000), h = Math.floor(ms % 86400_000 / 3600_000), m = Math.floor(ms % 3600_000 / 60000);
  if (d > 0) return `${d} 天 ${h} 小时`;
  if (h > 0) return `${h} 小时 ${m} 分`;
  return `${Math.max(m, 1)} 分钟`;
}
const resetLabel = (ts) => { const d = new Date(ts); return `${pad(d.getMonth() + 1)}-${pad(d.getDate())} ${WEEK[d.getDay()]} ${hm(d)}`; };
const dayTime = (ts) => { const d = new Date(ts); return `${WEEK[d.getDay()]} ${hm(d)}`; };
function dayWord(ts, now) {
  const d = new Date(ts), diff = dayDiff(ts, now);
  if (diff <= 0) return d.getHours() >= 18 ? "今晚" : "今天";
  if (diff === 1) return "明天";
  return WEEK[d.getDay()];
}
const when = (ts, now) => `${dayWord(ts, now)} ${hm(new Date(ts))}`;
function ago(iso, now) {
  const t = Date.parse(iso);
  if (!t) return "";
  const m = Math.floor((now - t) / 60000);
  if (m < 1) return "刚刚";
  if (m < 60) return `${m} 分钟前`;
  if (m < 1440) return `${Math.floor(m / 60)} 小时前`;
  return `${Math.floor(m / 1440)} 天前`;
}

// ---------- 额度推导：剩余、节奏、文案 ----------
function derive(u, now) {
  const used = Math.min(100, Math.max(0, u.used_percent));
  const remain = 100 - used, R = Math.round(remain), U = Math.round(used);
  const reset = Date.parse(u.reset_at), span = u.window_minutes * 60000;
  const elapsedMs = Math.min(span, Math.max(0, now - (reset - span)));
  const elapsed = span > 0 ? elapsedMs / span : 0;
  const leftMs = Math.max(0, reset - now);
  // 匀速外推：按「已用 / 已过时间」的速度，剩余额度能撑到什么时候
  const exhaustAt = used > 0 && elapsedMs > 0 ? now + remain / (used / elapsedMs) : Infinity;
  const fast = used < 100 && elapsedMs >= SIX_HOURS && exhaustAt < reset;
  const v = { R, U, E: Math.round(elapsed * 100), reset, leftMs, pace: (1 - elapsed) * 100, exhaustAt };

  if (used >= 100) return { ...v, tone: "t-off", tag: "已用完", text: `本周额度用完了，${dayTime(reset)} 自动恢复。`, pillNum: "用完", pillMeta: `${dayTime(reset)} 恢复`, metaTone: false };
  if (remain < 15) return { ...v, tone: "t-low", tag: "告急",
    text: fast ? `照这个速度，${when(exhaustAt, now)} 左右用完。重要的活先排前面。` : `只剩 ${R}%，${dur(leftMs)}后重置。`,
    pillMeta: fast ? `${when(exhaustAt, now)} 左右用完` : `${dur(leftMs)}后重置`, metaTone: true };
  if (fast) return { ...v, tone: "t-warn", tag: "偏快",
    text: `照这个速度，${when(exhaustAt, now)} 左右用完，比重置早 ${dur(reset - exhaustAt)}。`,
    pillMeta: `偏快 · ${dayWord(exhaustAt, now)}用完`, metaTone: true };
  return { ...v, tone: "t-ok", tag: "很稳",
    text: elapsedMs < SIX_HOURS ? `这一周刚开始，已用 ${U}%。` : `已过 ${v.E}% 的时间，只用了 ${U}%，照这样用完全够。`,
    pillMeta: `${dur(leftMs)}后重置`, metaTone: false };
}

const ERRORS = {
  no_key: ["未配置", "没找到 sub2api key", "本机 Codex 配置里没有找到 sub2api 的 key。"],
  not_found: ["无数据", "这个 key 查不到额度", "号池里查不到这个 key 的额度数据，key 可能已停用。"],
};

// ---------- 渲染 ----------
function setTone(tone) { w.classList.remove("t-ok", "t-warn", "t-low", "t-off"); w.classList.add(tone); }
function setPillNum(html, cls) { const el = $("p-num"); el.className = "num" + (cls ? " " + cls : ""); el.innerHTML = html; }

function render() {
  const now = Date.now(), u = state.data, err = state.error;
  if (u) {
    const v = derive(u, now);
    const offline = !!err;
    setTone(offline ? "t-off" : v.tone);
    orb.style.setProperty("--h", `${v.R}%`);
    orb.classList.toggle("dim", offline);
    orb.classList.toggle("empty", v.R <= 0);
    if (v.pillNum && !offline) setPillNum(v.pillNum, "word");
    else setPillNum(`${v.R}%<small>剩余</small>`, offline ? "dim" : "");
    const meta = $("p-meta");
    meta.textContent = offline ? `连不上号池 · 上次 ${hm(new Date(state.lastOk))}` : v.pillMeta;
    meta.classList.toggle("tone", !offline && v.metaTone);

    $("c-group").textContent = u.group;
    $("c-num").innerHTML = `${v.R}<small>%</small><em>剩余</em>`;
    $("c-left").textContent = dur(v.leftMs);
    $("c-fill").style.setProperty("--w", `${v.R}%`);
    const pace = $("c-pace");
    pace.style.setProperty("--p", `${v.pace}%`);
    $("c-tag").textContent = offline ? "离线" : v.tag;
    $("c-text").textContent = offline ? `连不上号池，显示的是 ${hm(new Date(state.lastOk))} 的数据，稍后自动重试。` : v.text;
    const synced = ago(u.updated_at, now);
    $("c-foot").textContent = `${resetLabel(v.reset)} 重置` + (synced ? ` · ${synced}同步` : "");
    if (!offline) maybeNotify(u, v, now);
  } else {
    const [tag, meta, text] = ERRORS[err] || (err ? ["离线", "连不上号池", "暂时连不上号池，稍后自动重试。"] : ["连接中", "正在连接号池…", "正在连接号池…"]);
    setTone("t-off");
    orb.style.setProperty("--h", "0%");
    orb.classList.add("empty");
    setPillNum("—", "dim");
    $("p-meta").textContent = meta;
    $("p-meta").classList.remove("tone");
    $("c-tag").textContent = tag;
    $("c-text").textContent = text;
  }
  return resizeWindow();
}

// 剩 20% / 10% 各提醒一次，每个额度周期（按 reset_at 区分）只提醒一次
function maybeNotify(u, v, now) {
  const level = v.R <= 10 ? 10 : v.R <= 20 ? 20 : 0;
  if (!level || v.R <= 0) return;
  const key = `notified:${u.reset_at}`;
  const done = +(localStorage.getItem(key) || 100);
  if (level >= done) return;
  localStorage.setItem(key, String(level));
  const body = v.exhaustAt < v.reset ? `照这个速度，${when(v.exhaustAt, now)} 左右用完。` : `${resetLabel(v.reset)} 重置。`;
  invoke("notify", { title: `本周额度只剩 ${v.R}%`, body }).catch(() => {});
}

// ---------- 轮询 ----------
async function poll() {
  if (state.inflight) return;
  state.inflight = true;
  $("c-refresh").classList.add("spin");
  try {
    state.data = await invoke("fetch_usage");
    state.error = null; state.lastOk = Date.now(); state.fails = 0;
  } catch (e) {
    state.error = String(e); state.fails++;
    if (ERRORS[state.error]) state.data = null;
  } finally {
    state.inflight = false;
    $("c-refresh").classList.remove("spin");
  }
  render();
  clearTimeout(state.pollTimer);
  state.pollTimer = setTimeout(poll, state.fails ? BACKOFF_MS[Math.min(state.fails, 3) - 1] : POLL_MS);
}

// ---------- 形态与窗口尺寸 ----------
let sizeKey = "";
const windowSize = (shape) => ({
  width: shape.offsetWidth + 2 * MARGIN, height: shape.offsetHeight + 2 * MARGIN,
});
async function resizeWindow(anchor = w.dataset.anchor) {
  const cardSize = windowSize(card);
  const { width, height } = state.open ? cardSize : windowSize(pill);
  const sx = pill.offsetWidth / card.offsetWidth, sy = pill.offsetHeight / card.offsetHeight;
  card.style.setProperty("--sx", sx);
  card.style.setProperty("--sy", sy);
  const key = `${width}x${height}/${cardSize.width}x${cardSize.height}`;
  if (key === sizeKey && anchor === w.dataset.anchor) return;
  sizeKey = key;
  w.dataset.anchor = await invoke("resize", { width, height, anchor, card: cardSize });
}

// 展开前放开可见区域，收回时等过渡结束再裁掉透明区域。
async function setOpen(open) {
  if (state.want === open) return;
  state.want = open;
  if (open) {
    state.open = true;
    await resizeWindow();
    if (!state.want) return;
    w.classList.add("open");
    if (Date.now() - state.lastOk > 15_000) poll();
  } else {
    w.classList.remove("open");
    await Promise.allSettled(card.getAnimations().map((a) => a.finished));
    if (state.want) return;
    state.open = false;
    await resizeWindow();
  }
}

// ---------- 悬停 ----------
const root = document.documentElement;
const mac = navigator.userAgent.includes("Mac");
let hoverTimer, press, waitForExit = false;
function hover(inside, over) {
  if (press) return;
  if (!inside) waitForExit = false;
  // 保存光标所在区域，形态切换不改变区域的含义。
  const zone = !inside ? "outside" : over ? "content" : "margin";
  if (zone === state.hover) return;
  state.hover = zone;
  clearTimeout(hoverTimer);
  if (waitForExit || state.pinned) return;
  if (!state.want && over) hoverTimer = setTimeout(() => setOpen(true), HOVER_MS);
  if (!mac && state.want && !inside) hoverTimer = setTimeout(() => setOpen(false), LEAVE_MS);
}
// macOS 只听原生采样。离开满 0.5 秒后由 Rust 先确认光标仍在窗外，再通知收回。
if (mac) {
  listen("widget://hover", ({ payload }) => hover(payload.inside, payload.over));
  listen("widget://leave", () => {
    if (!press && !state.pinned && state.hover === "outside") setOpen(false);
  });
} else {
  // 进出由系统窗口区域决定。client 坐标仍相对完整 WebView，形态的偏移相对 #w。
  const checkHover = (e) => {
    const shape = state.open ? card : pill;
    const x = e.clientX - MARGIN - shape.offsetLeft, y = e.clientY - MARGIN - shape.offsetTop;
    hover(true, x >= 0 && x < shape.offsetWidth && y >= 0 && y < shape.offsetHeight);
  };
  root.addEventListener("mouseenter", checkHover);
  root.addEventListener("mousemove", checkHover);
  root.addEventListener("mouseleave", () => hover(false, false));
}

// ---------- 点击与拖动 ----------
// 保留指针捕获直到松手。原生拖动会接管 mouseup，无法可靠地区分单击和拖动。
w.addEventListener("pointerdown", (e) => {
  if (e.button !== 0 || e.target.closest(".rf")) return;
  clearTimeout(hoverTimer);
  root.setPointerCapture(e.pointerId);
  // 拖动的是整个原生窗口。只有 macOS 的窗口原点与 WebView 原点不同。
  const shape = state.open ? card : pill;
  press = {
    x: e.screenX, y: e.screenY,
    left: e.clientX - (mac ? shape.offsetLeft : 0), top: e.clientY - (mac ? shape.offsetTop : 0),
  };
});
function move(e) {
  if (!press) return;
  const dx = e.screenX - press.x, dy = e.screenY - press.y;
  if (!press.position && Math.hypot(dx, dy) <= 4) return;
  if (dx === 0 && dy === 0) return;
  if (!state.open) sway(dx);
  press.x = e.screenX;
  press.y = e.screenY;
  // 用屏幕坐标减去最初的抓取点，避免按窗口相对位移累加误差。
  press.position = { x: e.screenX - press.left, y: e.screenY - press.top };
  if (e.type === "pointermove") invoke("drag", press.position);
}
root.addEventListener("pointermove", move);
async function release(e) {
  if (!press) return;
  if (e.type === "pointerup") move(e);
  const { position } = press;
  press = null;
  state.hover = "content";
  if (position) {
    waitForExit = !state.want;
    const anchor = await invoke("drag", { ...position, pill: windowSize(pill) });
    if (anchor && anchor !== w.dataset.anchor) await resizeWindow(anchor);
  } else if (e.type === "pointerup" && !state.want) {
    setOpen(true);
  }
}
root.addEventListener("pointerup", release);
root.addEventListener("lostpointercapture", release);

let tilt = 0, tiltTimer;
function sway(dx) {
  tilt = Math.max(-24, Math.min(24, tilt * 0.6 - dx * 1.2));
  liq.classList.add("dragging");
  liq.style.transform = `rotate(${tilt}deg)`;
  clearTimeout(tiltTimer);
  tiltTimer = setTimeout(() => {                 // 停下后回弹
    liq.classList.remove("dragging");
    liq.style.transform = "rotate(0deg)";
    tilt = 0;
  }, 140);
}

// ---------- 菜单与设置 ----------
document.addEventListener("contextmenu", (e) => { e.preventDefault(); invoke("show_menu"); });
$("c-refresh").addEventListener("click", () => poll());
listen("widget://refresh", () => poll());
listen("widget://pin", ({ payload }) => {
  clearTimeout(hoverTimer);
  state.pinned = !!payload.pinned;
  if (state.pinned) setOpen(true);
  else if (state.hover === "outside") setOpen(false);
});

(async () => {
  const s = await invoke("get_settings");
  state.pinned = !!s.pinned;
  await render();
  if (state.pinned) setOpen(true);
  poll();
  setInterval(render, 60_000);                   // 相对时间（x 分钟前、倒计时）每分钟刷新一次
})();
