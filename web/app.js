// tiktokrich – Web-Oberfläche (ohne Build-Schritt, ohne Abhängigkeiten)
const $ = (id) => document.getElementById(id);
const state = { chats: [], current: null, models: [], defaultModel: "sonnet", running: false, loginTimer: null, accounts: [], loginAcc: 1, usageTimer: null };

async function api(path, opts = {}) {
  const res = await fetch("/api" + path, {
    method: opts.method || "GET",
    headers: opts.body !== undefined ? { "content-type": "application/json" } : {},
    body: opts.body !== undefined ? JSON.stringify(opts.body) : undefined,
  });
  if (res.status === 401 && path !== "/session") { show("lock"); throw new Error("Passwort nötig"); }
  const text = await res.text();
  let data; try { data = JSON.parse(text); } catch { data = text; }
  if (!res.ok) throw new Error((data && data.error) || text || res.statusText);
  return data;
}

function show(screen) {
  for (const s of ["lock", "login", "app"]) $(s).classList.toggle("hidden", s !== screen);
}

// ---------- Start ----------
async function boot() {
  const s = await api("/session");
  if (!s.unlocked) return show("lock");
  await loadAccounts();
  if (!state.accounts.some((a) => a.loggedIn)) return openLogin(1);
  show("app");
  await Promise.all([loadModels(), loadChats()]);
  await openFromUrl();
}

// ---------- Adressen: / (neuester Chat) und /c/<id> (ein bestimmter Chat) ----------
function urlChatId() {
  const m = location.pathname.match(/^\/c\/([\w-]+)\/?$/);
  return m ? m[1] : null;
}

async function openFromUrl() {
  const id = urlChatId();
  if (id && (await openChat(id, "replace").catch(() => false))) return;
  if (state.chats[0]) return openChat(state.chats[0].id, "replace");
  await newChat("replace");
}

window.addEventListener("popstate", () => { if ($("app").classList.contains("hidden")) return; openFromUrl(); });

$("lock-form").onsubmit = async (e) => {
  e.preventDefault();
  try { await api("/session", { method: "POST", body: { password: $("lock-pw").value } }); boot(); }
  catch (err) { $("lock-err").textContent = err.message; }
};

// ---------- Claude-Login (claude auth login im Hintergrund-Terminal) ----------
async function openLogin(acc, err) {
  state.loginAcc = acc === 2 ? 2 : 1;
  const other = state.accounts.some((a) => a.loggedIn);
  $("login-title").textContent = other || acc === 2 ? `Claude-Konto ${state.loginAcc} verbinden` : "Mit Claude anmelden";
  $("login-back").classList.toggle("hidden", !other);
  show("login");
  $("login-err").textContent = err || "";
  const st = await api("/auth/login").catch(() => ({ active: false }));
  renderLogin(st);
  if (st.active && st.running) pollLogin();
}

function renderLogin(st) {
  const step2 = st.active && st.running && st.url;
  $("login-step1").classList.toggle("hidden", !!(st.active && st.running));
  $("login-step2").classList.toggle("hidden", !step2);
  if (st.url) $("login-url").href = st.url;
  $("login-out").textContent = st.output || "";
  // letzte Meldung der CLI nach einer Eingabe (z. B. "That doesn't look like the full code…")
  const lines = (st.output || "").split("\n").filter((l) => l.trim() && !/Paste code here/.test(l));
  const afterInput = /Paste code here[^\n]*>\s*\S/.test(st.output || "");
  $("login-wait").textContent = st.active && st.running && !st.url ? "Starte Claude-CLI…"
    : afterInput && lines.length ? "Claude sagt: " + lines[lines.length - 1] : "";
}

function pollLogin() {
  clearInterval(state.loginTimer);
  state.loginTimer = setInterval(async () => {
    const st = await api("/auth/login").catch(() => null);
    if (!st) return;
    renderLogin(st);
    if (!st.active || !st.running) {
      clearInterval(state.loginTimer);
      const status = await api(`/auth/status?account=${state.loginAcc}`).catch(() => ({}));
      if (status.loggedIn) boot();
      else if (st.active) $("login-err").textContent = "Anmeldung nicht geklappt – siehe Terminal-Ausgabe. Nochmal versuchen?";
    }
  }, 1000);
}

$("login-start").onclick = async () => {
  $("login-err").textContent = "";
  try {
    const st = await api("/auth/login", { method: "POST", body: { console: $("login-console").checked, account: state.loginAcc } });
    renderLogin(st);
    pollLogin();
  } catch (e) { $("login-err").textContent = e.message; }
};

$("code-form").onsubmit = async (e) => {
  e.preventDefault();
  try {
    await api("/auth/login/input", { method: "POST", body: { text: $("code").value } });
    $("code").value = "";
    $("login-wait").textContent = "Prüfe Code…";
  } catch (err) { $("login-err").textContent = err.message; }
};

$("login-cancel").onclick = async () => {
  clearInterval(state.loginTimer);
  await api("/auth/login", { method: "DELETE" });
  renderLogin({ active: false });
};

$("token-form").onsubmit = async (e) => {
  e.preventDefault();
  try { await api("/auth/token", { method: "POST", body: { token: $("token").value, account: state.loginAcc } }); $("token").value = ""; boot(); }
  catch (err) { $("login-err").textContent = err.message; }
};

$("login-back").onclick = async () => {
  clearInterval(state.loginTimer);
  await api("/auth/login", { method: "DELETE" }).catch(() => {});
  boot();
};

// ---------- Konten & Limits ----------
async function loadAccounts() {
  const [r, el] = await Promise.all([api("/accounts").catch(() => ({ accounts: [] })), api("/elevenlabs").catch(() => ({ connected: false }))]);
  state.accounts = r.accounts;
  renderAccounts();
  renderEleven(el);
}

// ElevenLabs: Sprecherstimmen per API (Key wird auf dem Server gespeichert)
function renderEleven(e) {
  const box = $("eleven");
  box.innerHTML = "";
  if (!e.connected) {
    const d = document.createElement("details");
    d.innerHTML = '<summary class="small muted">ElevenLabs-Stimmen verbinden</summary>'
      + '<form class="row"><input placeholder="API-Key (sk_…)" autocomplete="off" required><button>OK</button></form><div class="small error"></div>';
    d.querySelector("form").onsubmit = async (ev) => {
      ev.preventDefault();
      try { await api("/elevenlabs", { method: "POST", body: { key: d.querySelector("input").value } }); loadAccounts(); }
      catch (err) { d.querySelector(".error").textContent = err.message; }
    };
    box.appendChild(d);
    return;
  }
  const head = document.createElement("div");
  head.className = "acc-head";
  const name = document.createElement("div");
  name.className = "small";
  name.textContent = "ElevenLabs" + (e.tier ? ` (${e.tier})` : "");
  const out = document.createElement("button");
  out.className = "link small"; out.textContent = "Trennen";
  out.onclick = async () => { if (confirm("ElevenLabs-Key entfernen?")) { await api("/elevenlabs", { method: "DELETE" }); loadAccounts(); } };
  head.append(name, out);
  box.appendChild(head);
  if (e.limit) {
    const pct = Math.max(0, Math.min(100, Math.round((e.used / e.limit) * 100)));
    const row = document.createElement("div");
    row.className = "usage";
    row.innerHTML = '<div class="u-line small"><span>Zeichen</span><b></b></div><div class="bar"><i></i></div>';
    row.querySelector("b").textContent = `${e.used.toLocaleString("de")} / ${e.limit.toLocaleString("de")}`;
    const fill = row.querySelector("i");
    fill.style.width = pct + "%";
    fill.className = pct >= 90 ? "hi" : pct >= 70 ? "mid" : "";
    box.appendChild(row);
  }
  if (e.error) { const x = document.createElement("div"); x.className = "small muted"; x.textContent = e.error; box.appendChild(x); }
}

function resetIn(iso) {
  const ms = new Date(iso) - Date.now();
  if (!iso || isNaN(ms) || ms <= 0) return "";
  const min = Math.round(ms / 60000), h = Math.floor(min / 60);
  if (h >= 24) return `Reset in ${Math.floor(h / 24)} T ${h % 24} h`;
  return h ? `Reset in ${h} h ${min % 60} min` : `Reset in ${min} min`;
}

function renderAccounts() {
  const box = $("accounts");
  box.innerHTML = "";
  const any = state.accounts.some((a) => a.loggedIn);
  for (const a of state.accounts) {
    const el = document.createElement("div");
    el.className = "acc";
    if (!a.loggedIn) {
      if (any) {
        const b = document.createElement("button");
        b.className = "link small"; b.textContent = `＋ Konto ${a.id} verbinden`;
        b.onclick = () => openLogin(a.id);
        el.appendChild(b);
        box.appendChild(el);
      }
      continue;
    }
    const head = document.createElement("div");
    head.className = "acc-head";
    const name = document.createElement("div");
    name.className = "small";
    name.textContent = `${a.id} · ${a.email || (a.tokenLogin ? "Token-Login" : "Angemeldet")}${a.subscriptionType ? " (" + a.subscriptionType + ")" : ""}`;
    const out = document.createElement("button");
    out.className = "link small"; out.textContent = "Abmelden";
    out.onclick = async () => {
      if (!confirm(`Claude-Konto ${a.id} auf diesem Server abmelden?`)) return;
      await api(`/auth/logout?account=${a.id}`, { method: "POST" });
      boot();
    };
    head.append(name, out);
    el.appendChild(head);
    const u = a.usage || {};
    for (const w of u.windows || []) {
      const pct = Math.max(0, Math.min(100, Math.round(w.percent)));
      const row = document.createElement("div");
      row.className = "usage";
      row.innerHTML = '<div class="u-line small"><span></span><b></b></div><div class="bar"><i></i></div><div class="u-reset muted"></div>';
      row.querySelector("span").textContent = w.label;
      row.querySelector("b").textContent = pct + " %";
      const fill = row.querySelector("i");
      fill.style.width = pct + "%";
      fill.className = pct >= 90 ? "hi" : pct >= 70 ? "mid" : "";
      row.querySelector(".u-reset").textContent = resetIn(w.resets_at);
      el.appendChild(row);
    }
    if (u.error) {
      const e = document.createElement("div");
      e.className = "small muted"; e.textContent = u.error;
      el.appendChild(e);
    }
    box.appendChild(el);
  }
  renderAccountSelect();
}

// Konto-Auswahl im Kopf: nur sichtbar, wenn beide Konten verbunden sind
function renderAccountSelect(chat) {
  const sel = $("account");
  const logged = state.accounts.filter((a) => a.loggedIn);
  sel.classList.toggle("hidden", logged.length < 2);
  const cur = chat !== undefined ? chat : state.current;
  const want = cur ? cur.account : Number(localStorage.getItem("account")) || logged[0]?.id || 1;
  sel.innerHTML = "";
  for (const a of logged) {
    const o = document.createElement("option");
    o.value = a.id; o.textContent = `Konto ${a.id}`; o.title = a.email || "";
    o.selected = a.id === want;
    sel.appendChild(o);
  }
  // an ein Konto gebunden, sobald im Chat geschrieben wurde (die Session liegt im Konto)
  sel.disabled = !!(cur && cur.messages && cur.messages.length);
}

$("account").onchange = async () => {
  const acc = Number($("account").value);
  localStorage.setItem("account", acc);
  if (state.current) {
    const c = await api(`/chats/${state.current.id}`, { method: "PATCH", body: { account: acc } }).catch(() => null);
    if (c) state.current.account = c.account;
  }
};

// Limits regelmäßig auffrischen (Server hält sie 60 s im Cache)
clearInterval(state.usageTimer);
state.usageTimer = setInterval(() => { if (!document.hidden && !$("app").classList.contains("hidden")) loadAccounts(); }, 60000);

// ---------- Modelle ----------
async function loadModels() {
  const r = await api("/models").catch(() => ({ models: [], default: "sonnet" }));
  state.models = r.models;
  state.defaultModel = localStorage.getItem("model") || r.default;
  renderModels(state.defaultModel);
}

function renderModels(selected) {
  const sel = $("model");
  sel.innerHTML = "";
  const list = [...state.models];
  if (selected && !list.some((m) => m.id === selected)) list.unshift({ id: selected, name: selected });
  for (const m of list) {
    const o = document.createElement("option");
    o.value = m.id; o.textContent = m.name; o.selected = m.id === selected;
    sel.appendChild(o);
  }
}

$("model").onchange = async () => {
  const m = $("model").value;
  localStorage.setItem("model", m);
  if (state.current) await api(`/chats/${state.current.id}`, { method: "PATCH", body: { model: m } }).catch(() => {});
};

// ---------- Chats ----------
async function loadChats() {
  state.chats = await api("/chats");
  renderChatList();
}

function renderChatList() {
  const nav = $("chat-list");
  nav.innerHTML = "";
  for (const c of state.chats) {
    const el = document.createElement("div");
    el.className = "chat-item" + (state.current && state.current.id === c.id ? " active" : "");
    const span = document.createElement("span");
    span.textContent = c.title;
    const del = document.createElement("button");
    del.textContent = "✕"; del.title = "Löschen";
    del.onclick = async (e) => {
      e.stopPropagation();
      if (!confirm(`„${c.title}“ löschen?`)) return;
      await api(`/chats/${c.id}`, { method: "DELETE" });
      await loadChats();
      if (state.current && state.current.id === c.id) {
        if (state.chats[0]) openChat(state.chats[0].id, "push"); else newChat();
      }
    };
    el.append(span, del);
    el.onclick = () => { openChat(c.id, "push"); $("app").classList.remove("menu-open"); };
    nav.appendChild(el);
  }
}

// „Neuer Chat“ legt sofort einen Chat an (mit eigener Adresse); ein leerer vorhandener wird wiederverwendet
async function newChat(nav) {
  const empty = state.chats.find((c) => c.empty);
  if (empty) return openChat(empty.id, nav || "push");
  const accSel = $("account");
  const account = accSel.classList.contains("hidden") ? undefined : Number(accSel.value);
  const model = localStorage.getItem("model") || state.defaultModel;
  const chat = await api("/chats", { method: "POST", body: { model, account } });
  await loadChats();
  return openChat(chat.id, nav || "push");
}

// nav: "push" = neuer Verlaufseintrag, "replace" = Adresse ersetzen, sonst (Zurück-Taste) nichts ändern
async function openChat(id, nav) {
  const seq = (state.openSeq = (state.openSeq || 0) + 1);
  const chat = await api(`/chats/${id}`);
  if (seq !== state.openSeq) return true; // inzwischen wurde ein anderer Chat geöffnet
  state.current = chat;
  const url = `/c/${id}`;
  if (location.pathname !== url) history[nav === "replace" ? "replaceState" : "pushState"](null, "", url);
  document.title = `${chat.title} · tiktokrich`;
  $("chat-title").textContent = chat.title;
  renderModels(chat.model);
  renderAccountSelect(chat);
  renderMessages(chat.messages);
  renderChatList();
  setRunning(chat.running);
  if (chat.running) waitForRun(id);
  $("input").focus();
  return true;
}

// Läuft noch eine Antwort (z. B. Seite neu geladen)? Dann nachschauen, bis sie fertig ist.
async function waitForRun(id) {
  const box = $("messages");
  const p0 = state.current.progress || {};
  const out = document.createElement("div");
  out.className = "msg assistant";
  if (p0.text) out.innerHTML = markdown(p0.text);
  box.appendChild(out);
  const prog = progressEl(p0.started);
  prog.set(p0.step, p0.steps);
  box.appendChild(prog.el);
  box.scrollTop = box.scrollHeight;
  try {
    while (state.current && state.current.id === id) {
      await new Promise((r) => setTimeout(r, 1500));
      const chat = await api(`/chats/${id}`).catch(() => null);
      if (!chat) continue;
      if (chat.running) {
        const p = chat.progress || {};
        prog.set(p.step, p.steps);
        if (p.text) out.innerHTML = markdown(p.text);
        continue;
      }
      if (state.current && state.current.id === id) { state.current = chat; renderMessages(chat.messages); setRunning(false); }
      return;
    }
  } finally {
    prog.stop();
  }
}

// Fortschritt einer laufenden Antwort: Spinner, laufende Zeit, aktueller Schritt
function progressEl(started) {
  const t0 = started || Date.now();
  const el = document.createElement("div");
  el.className = "progress";
  el.innerHTML = '<span class="spin"></span><div><div class="p-head">Claude arbeitet <span class="p-time">0:00</span>'
    + '<span class="p-steps"></span></div><div class="p-step small muted"></div></div>';
  const tick = () => {
    const sec = Math.max(0, Math.floor((Date.now() - t0) / 1000));
    el.querySelector(".p-time").textContent = `· ${Math.floor(sec / 60)}:${String(sec % 60).padStart(2, "0")}`;
  };
  tick();
  const timer = setInterval(tick, 1000);
  return {
    el,
    set(step, steps) {
      el.querySelector(".p-step").textContent = step && step !== "startet" ? step : "denkt nach …";
      el.querySelector(".p-steps").textContent = steps ? ` · ${steps} ${steps === 1 ? "Schritt" : "Schritte"}` : "";
    },
    stop() { clearInterval(timer); el.remove(); },
  };
}

$("new-chat").onclick = () => { newChat(); $("app").classList.remove("menu-open"); };
$("menu").onclick = () => $("app").classList.toggle("menu-open");
$("backdrop").onclick = () => $("app").classList.remove("menu-open");

// ---------- Nachrichten ----------
function renderMessages(msgs) {
  const box = $("messages");
  box.innerHTML = "";
  if (!msgs.length) {
    box.innerHTML = '<div class="empty"><div class="logo">✳</div><p>Welches Video soll es werden?</p><div class="styles"></div>'
      + '<p class="small muted">Stil antippen, Idee dazuschreiben, abschicken. Das fertige Video erscheint hier im Chat.</p></div>';
    const wrap = box.querySelector(".styles");
    for (const [name, label] of STYLES) {
      const b = document.createElement("button");
      b.type = "button"; b.className = "chip"; b.textContent = label; b.title = "/" + name;
      b.onclick = () => { const t = $("input"); t.value = `/${name} ` + t.value.replace(/^\/\S+\s*/, ""); t.focus(); autosize(); };
      wrap.appendChild(b);
    }
    return;
  }
  for (const m of msgs) box.appendChild(messageEl(m));
  box.scrollTop = box.scrollHeight;
}

function messageEl(m) {
  const el = document.createElement("div");
  el.className = `msg ${m.role}` + (m.error ? " error" : "");
  if (m.role === "user") el.textContent = m.text;
  else el.innerHTML = markdown(m.text);
  if (m.files && m.files.length && state.current) el.appendChild(mediaEl(state.current.id, m.files));
  return el;
}

// Videos/Bilder, die Claude erzeugt hat: direkt ansehen + herunterladen
function mediaEl(chatId, files) {
  const box = document.createElement("div");
  box.className = "media";
  // Kontaktbögen (*.sheet.jpg) nach hinten, Videos zuerst
  const rank = (f) => (/\.(mp4|webm|mov)$/i.test(f) ? 0 : /\.sheet\./i.test(f) ? 2 : 1);
  for (const f of [...files].sort((a, b) => rank(a) - rank(b))) {
    const url = `/api/chats/${chatId}/files/${f.split("/").map(encodeURIComponent).join("/")}`;
    const item = document.createElement("figure");
    let view;
    if (/\.(mp4|webm|mov)$/i.test(f)) {
      view = document.createElement("video");
      view.controls = true; view.playsInline = true; view.preload = "metadata"; view.loop = true;
    } else if (/\.(mp3|wav|m4a)$/i.test(f)) {
      view = document.createElement("audio"); view.controls = true; view.preload = "none";
    } else {
      view = document.createElement("img"); view.loading = "lazy"; view.alt = f;
      view.onclick = () => window.open(url, "_blank");
    }
    view.src = url;
    const cap = document.createElement("figcaption");
    const name = document.createElement("span"); name.textContent = f;
    const dl = document.createElement("a");
    dl.href = url + "?dl=1"; dl.textContent = "⬇ Herunterladen"; dl.setAttribute("download", f.split("/").pop());
    cap.append(name, dl);
    item.append(view, cap);
    box.appendChild(item);
  }
  return box;
}

function setRunning(on) {
  state.running = on;
  $("send").classList.toggle("hidden", on);
  $("stop").classList.toggle("hidden", !on);
}

$("stop").onclick = () => state.current && api(`/chats/${state.current.id}/stop`, { method: "POST" });

$("input").addEventListener("input", autosize);
// ---------- /-Befehle vorschlagen ----------
const slash = { items: [], sel: 0 };

function slashUpdate() {
  const v = $("input").value;
  const m = v.match(/^\/([\w-]*)$/);
  const box = $("slash");
  if (!m) { box.classList.add("hidden"); slash.items = []; return; }
  const q = m[1].toLowerCase();
  slash.items = STYLES.filter(([cmd, name, desc]) => !q || cmd.includes(q) || name.toLowerCase().includes(q) || desc.toLowerCase().includes(q))
    .sort((a, b) => (b[0].startsWith(q) ? 1 : 0) - (a[0].startsWith(q) ? 1 : 0));
  slash.sel = Math.min(slash.sel, Math.max(0, slash.items.length - 1));
  box.innerHTML = "";
  if (!slash.items.length) {
    box.innerHTML = '<div class="slash-empty">Kein Befehl gefunden</div>';
  }
  slash.items.forEach(([cmd, name, desc, ex], i) => {
    const row = document.createElement("div");
    row.className = "slash-item" + (i === slash.sel ? " sel" : "");
    row.innerHTML = `<div><b>/${esc(cmd)}</b> <span class="muted">${esc(name)}</span></div><div class="small muted">${esc(desc)} · z. B. „${esc(ex)}“</div>`;
    row.onmousedown = (e) => { e.preventDefault(); slashPick(i); };
    row.onmousemove = () => { if (slash.sel !== i) { slash.sel = i; slashMark(); } };
    box.appendChild(row);
  });
  box.classList.remove("hidden");
}

function slashMark() {
  [...$("slash").children].forEach((el, i) => el.classList.toggle("sel", i === slash.sel));
  $("slash").children[slash.sel]?.scrollIntoView({ block: "nearest" });
}

function slashPick(i) {
  const it = slash.items[i];
  if (!it) return;
  const t = $("input");
  t.value = `/${it[0]} `;
  slashUpdate();
  t.focus(); autosize();
}

$("input").addEventListener("input", () => { slash.sel = 0; slashUpdate(); });
$("input").addEventListener("blur", () => $("slash").classList.add("hidden"));
$("input").addEventListener("focus", slashUpdate);

$("input").addEventListener("keydown", (e) => {
  if (slash.items.length && !$("slash").classList.contains("hidden")) {
    if (e.key === "ArrowDown" || e.key === "ArrowUp") {
      e.preventDefault();
      const n = slash.items.length;
      slash.sel = (slash.sel + (e.key === "ArrowDown" ? 1 : n - 1)) % n;
      slashMark();
      return;
    }
    if ((e.key === "Enter" || e.key === "Tab") && !e.shiftKey && !e.isComposing) {
      e.preventDefault();
      slashPick(slash.sel);
      return;
    }
    if (e.key === "Escape") { e.preventDefault(); $("slash").classList.add("hidden"); return; }
  }
  if (e.key === "Enter" && !e.shiftKey && !e.isComposing && matchMedia("(pointer: fine)").matches) {
    e.preventDefault();
    $("composer").requestSubmit();
  }
});
function autosize() { const t = $("input"); t.style.height = "auto"; t.style.height = Math.min(t.scrollHeight, 220) + "px"; }

$("composer").onsubmit = async (e) => {
  e.preventDefault();
  const text = $("input").value.trim();
  if (!text || state.running) return;
  const model = $("model").value;
  if (!state.current) {
    const account = $("account").classList.contains("hidden") ? undefined : Number($("account").value);
    state.current = await api("/chats", { method: "POST", body: { model, account } });
    state.current.messages = [];
  }
  const id = state.current.id;
  const info = state.chats.find((c) => c.id === id);
  if (info) info.empty = false; // läuft schon: „Neuer Chat“ legt einen frischen an
  $("input").value = ""; autosize();
  const box = $("messages");
  if (!state.current.messages.length) box.innerHTML = "";
  state.current.messages.push({ role: "user", text });
  renderAccountSelect();
  box.appendChild(messageEl({ role: "user", text }));
  const out = document.createElement("div");
  out.className = "msg assistant cursor";
  box.appendChild(out);
  box.scrollTop = box.scrollHeight;
  setRunning(true);

  let answer = "";
  const prog = progressEl(Date.now());
  prog.set("", 0);
  box.appendChild(prog.el);
  box.scrollTop = box.scrollHeight;
  try {
    const res = await fetch(`/api/chats/${id}/messages`, {
      method: "POST", headers: { "content-type": "application/json" }, body: JSON.stringify({ text, model }),
    });
    if (!res.ok) throw new Error(await res.text());
    const reader = res.body.getReader();
    const dec = new TextDecoder();
    let buf = "";
    for (;;) {
      const { value, done } = await reader.read();
      if (done) break;
      buf += dec.decode(value, { stream: true });
      let i;
      while ((i = buf.indexOf("\n\n")) >= 0) {
        const block = buf.slice(0, i); buf = buf.slice(i + 2);
        const data = block.split("\n").filter((l) => l.startsWith("data:")).map((l) => l.slice(5).trimStart()).join("\n");
        if (!data) continue;
        const ev = JSON.parse(data);
        if (ev.t === "text") {
          answer += ev.d;
          const stick = box.scrollHeight - box.scrollTop - box.clientHeight < 80;
          const media = out.querySelector(".media");
          out.innerHTML = markdown(answer);
          if (media) out.appendChild(media);
          if (stick) box.scrollTop = box.scrollHeight;
        } else if (ev.t === "tool") {
          prog.set(ev.info || TOOL_NAMES[ev.name] || ev.name, ev.steps);
          const stick = box.scrollHeight - box.scrollTop - box.clientHeight < 80;
          if (stick) box.scrollTop = box.scrollHeight;
        } else if (ev.t === "files") {
          out.appendChild(mediaEl(id, ev.d));
          box.scrollTop = box.scrollHeight;
        } else if (ev.t === "done") {
          const media = out.querySelector(".media");
          if (ev.error) { out.classList.add("error"); out.innerHTML = markdown((answer ? answer + "\n\n" : "") + ev.error); }
          if (ev.stopped) out.innerHTML = markdown(answer + "\n\n_(abgebrochen)_");
          if (media && !out.contains(media)) out.appendChild(media);
        }
      }
    }
  } catch (err) {
    out.classList.add("error");
    out.textContent = "Fehler: " + err.message;
  } finally {
    out.classList.remove("cursor");
    prog.stop();
    if (state.current && state.current.id === id) setRunning(false);
    if (state.current && state.current.id === id) {
      const chat = await api(`/chats/${id}`).catch(() => null);
      if (chat) { state.current = chat; $("chat-title").textContent = chat.title; document.title = `${chat.title} · tiktokrich`; }
    }
    renderAccountSelect();
    loadChats();
    loadAccounts();
  }
};

// [Befehl, Name, Beschreibung, Beispiel]
const STYLES = [
  ["ps2", "PS2-Game", "PlayStation-2-Spielszene mit Radar, Fahndungssternen und MISSION PASSED", "Oma flieht vor der Polizei"],
  ["sims", "Sims", "Life-Sim von 2004: aufgeschnittenes Haus, schwebender Kristall, Bedürfnis-Balken", "mein Sim versucht Toast zu machen"],
  ["roblox", "Roblox", "Klötzchen-Spielwelt mit Ein-Wort-Untertiteln", "der Boden ist Lava, in der Schule"],
  ["minecraft", "Minecraft", "Voxel-Bau, der sich Block für Block selbst aufbaut", "kleines Häuschen Block für Block"],
  ["low-poly", "Low-Poly", "PS1-3D mit groben Pixeln und wackligen Kanten", "der Hund, der 10 Jahre am Bahnhof wartete"],
  ["anthropic", "Launch-Film", "ruhiger Film: fester Horizont, ganze Welten wechseln drumherum", "jeder Horizont, den Menschen überquert haben"],
  ["vox", "Vox-Collage", "Papier-Collage-Erklärung mit Pop-up-Karte, rotem Faden, Textmarker", "warum Flugzeuge Tibet meiden"],
  ["kurzgesagt", "Kurzgesagt", "Flat-Vektor-Weltall mit leuchtenden Planeten und Etiketten", "passen alle Planeten zwischen Erde und Mond?"],
  ["dan-koe", "Line-Art", "Schwarz-weiße Strichzeichnung: ein Punkt wächst zum Baum", "eine Entscheidung, dann die nächste"],
  ["stick-figure", "Strichmännchen + Stimme", "Strichmännchen-Erklärvideo mit Sprecher, Musik und Effekten", "warum trugen Piraten Augenklappen?"],
  ["zach-3d-films", "3D-Erklärfilm + Stimme", "3D-Cartoon-„Was wäre wenn“, getaktet auf den Sprecher", "hält eine Ritterrüstung einen Pfeil auf?"],
  ["map-route", "Karten-Route", "3D-Stadtkarte, auf der sich eine Route selbst zeichnet", "von zu Hause zum Gym, 2,8 km"],
  ["breakdown", "Explosionsansicht", "ein Handy fällt auseinander, jedes Teil beschriftet", "mein Handy, jedes Teil beschriftet"],
  ["graph", "Graph", "eine Linie und eine große Zahl, die hochzählt", "0 auf 100.000 Follower in 9 Monaten"],
  ["minimalistic-graphics", "Minimal", "feine Stufen und ein weißer Punkt", "jeder Schritt wirkt klein, bis du zurückschaust"],
];
const TOOL_NAMES = { Bash: "Shell", Read: "liest", Write: "schreibt", Edit: "ändert", Glob: "sucht Dateien", Grep: "sucht", Skill: "lädt Skill", TodoWrite: "plant" };

// ---------- Mini-Markdown (sicher: erst escapen, dann formatieren) ----------
function esc(s) { return s.replace(/[&<>"']/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" })[c]); }

function inline(s) {
  return s
    .replace(/`([^`]+)`/g, "<code>$1</code>")
    .replace(/\*\*([^*]+)\*\*/g, "<strong>$1</strong>")
    .replace(/(^|[\s(])[*_]([^*_\n]+)[*_](?=[\s).,!?:;]|$)/g, "$1<em>$2</em>")
    .replace(/\[([^\]]+)\]\((https?:\/\/[^\s)]+)\)/g, '<a href="$2" target="_blank" rel="noopener">$1</a>');
}

function markdown(src) {
  const parts = src.split(/```/);
  let html = "";
  parts.forEach((part, i) => {
    if (i % 2 === 1) {
      const nl = part.indexOf("\n");
      const code = nl >= 0 ? part.slice(nl + 1) : part;
      html += `<pre><code>${esc(code.replace(/\n$/, ""))}</code></pre>`;
      return;
    }
    let list = null;
    const close = () => { if (list) { html += `</${list}>`; list = null; } };
    let para = [];
    const flush = () => { if (para.length) { html += `<p>${para.join("<br>")}</p>`; para = []; } };
    for (const raw of part.split("\n")) {
      const line = esc(raw);
      let m;
      if (!raw.trim()) { flush(); close(); continue; }
      if ((m = line.match(/^(#{1,6})\s+(.*)/))) { flush(); close(); const n = Math.min(m[1].length + 1, 4); html += `<h${n}>${inline(m[2])}</h${n}>`; continue; }
      if ((m = line.match(/^\s*[-*•]\s+(.*)/))) { flush(); if (list !== "ul") { close(); html += "<ul>"; list = "ul"; } html += `<li>${inline(m[1])}</li>`; continue; }
      if ((m = line.match(/^\s*\d+[.)]\s+(.*)/))) { flush(); if (list !== "ol") { close(); html += "<ol>"; list = "ol"; } html += `<li>${inline(m[1])}</li>`; continue; }
      close();
      para.push(inline(line));
    }
    flush(); close();
  });
  return html;
}

boot().catch((e) => { document.body.insertAdjacentHTML("beforeend", `<p class="error" style="padding:20px">${esc(e.message)}</p>`); });
