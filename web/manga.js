"use strict";
// ======================= Manga: a Mihon-style library =======================
// Library (categories, sort, filter) · Updates · History · Browse (sources, global search, add a site)
// · manga page (chapters, downloads, selection) · migration · reader (paged / webtoon, tap zones, spreads).

const MG = { lib: null, sources: null, newCount: 0, sel: null, browse: new Map(), manga: new Map(), poll: null };
const MP = JSON.parse(localStorage.getItem("lumen.mlib") || "{}");
const mp = (k, d) => MP[k] ?? d;
function setMP(k, v) { MP[k] = v; localStorage.setItem("lumen.mlib", JSON.stringify(MP)); }

const MSUB = [["#/manga", "Library"], ["#/manga/updates", "Updates"], ["#/manga/history", "History"], ["#/manga/browse", "Browse"]];
const MICON = {
  dl: svg('<path d="M12 4v11"/><path d="M7 11l5 5 5-5"/><path d="M5 20h14"/>'),
  ok: svg('<circle cx="12" cy="12" r="9"/><path d="M8 12.5l2.7 2.7L16 10"/>'),
  err: svg('<circle cx="12" cy="12" r="9"/><path d="M12 7.5v5.5M12 16.5v.1"/>'),
  bm: svg('<path d="M7 4h10v16l-5-4-5 4z"/>'),
  bmon: '<svg viewBox="0 0 24 24" fill="currentColor"><path d="M7 4h10v16l-5-4-5 4z"/></svg>',
  play: '<svg viewBox="0 0 24 24" fill="currentColor"><path d="M8 5v14l11-7z"/></svg>',
  heart: svg('<path d="M12 20s-7-4.4-7-10a4 4 0 0 1 7-2.6A4 4 0 0 1 19 10c0 5.6-7 10-7 10z"/>'),
  heartOn: '<svg viewBox="0 0 24 24" fill="currentColor"><path d="M12 20s-7-4.4-7-10a4 4 0 0 1 7-2.6A4 4 0 0 1 19 10c0 5.6-7 10-7 10z"/></svg>',
  refresh: svg('<path d="M20 11a8 8 0 1 0-2.3 5.7"/><path d="M20 4v7h-7"/>'),
  globe: svg('<circle cx="12" cy="12" r="9"/><path d="M3 12h18M12 3c3 3.5 3 14.5 0 18M12 3c-3 3.5-3 14.5 0 18"/>'),
  filter: svg('<path d="M4 5h16l-6 8v6l-4-2v-4z"/>'),
  sort: svg('<path d="M7 4v16M3 16l4 4 4-4M17 20V4M13 8l4-4 4 4"/>'),
  grid: svg('<rect x="4" y="4" width="7" height="7" rx="1.5"/><rect x="13" y="4" width="7" height="7" rx="1.5"/><rect x="4" y="13" width="7" height="7" rx="1.5"/><rect x="13" y="13" width="7" height="7" rx="1.5"/>'),
  search: svg('<circle cx="11" cy="11" r="7"/><path d="M20 20l-3.5-3.5"/>'),
  more: svg('<circle cx="5" cy="12" r="1.3"/><circle cx="12" cy="12" r="1.3"/><circle cx="19" cy="12" r="1.3"/>'),
  check: svg('<rect x="4" y="4" width="16" height="16" rx="4"/><path d="M8.5 12.5l2.5 2.5 4.5-5"/>'),
  gear: svg('<circle cx="12" cy="12" r="3.2"/><path d="M12 2.5v2.2M12 19.3v2.2M4.6 4.6l1.6 1.6M17.8 17.8l1.6 1.6M2.5 12h2.2M19.3 12h2.2M4.6 19.4l1.6-1.6M17.8 6.2l1.6-1.6"/>'),
  plus: svg('<path d="M12 5v14M5 12h14"/>'),
  track: svg('<circle cx="12" cy="12" r="8.5"/><circle cx="12" cy="12" r="4.5"/><circle cx="12" cy="12" r="1"/>'),
  x: svg('<path d="M6 6l12 12M18 6L6 18"/>'),
  fs: svg('<path d="M4 9V4h5M20 9V4h-5M4 15v5h5M20 15v5h-5"/>'),
  list: svg('<path d="M8 6h12M8 12h12M8 18h12M4 6h.01M4 12h.01M4 18h.01"/>'),
};
const mCoverUrl = id => `/api/manga/cover/${id}`;
const coverBox = (url, title) => `<div class="ph2">${esc(title)}</div>${url ? `<img src="${esc(url)}" alt="" loading="lazy" onerror="this.remove()">` : ""}`;
const fmtNum = n => n == null ? "" : (Math.round(n * 100) / 100).toString();
const fmtDay = t => { if (!t) return ""; const d = new Date(t * 1000), now = new Date(); const days = Math.floor((new Date(now.toDateString()) - new Date(d.toDateString())) / 864e5); return days === 0 ? "Today" : days === 1 ? "Yesterday" : days < 7 ? d.toLocaleDateString(undefined, { weekday: "long" }) : d.toLocaleDateString(undefined, { day: "numeric", month: "short", year: d.getFullYear() === now.getFullYear() ? undefined : "numeric" }); };
const fmtDate = t => t ? new Date(t * 1000).toLocaleDateString(undefined, { day: "numeric", month: "short", year: "numeric" }) : "";

function mHead(cur, extra = "") {
  const tabs = `<div class="tabs">${RSECT.map(([k, label]) => `<a href="${k === "manga" ? "#/manga" : "#/read?tab=" + k}" class="${k === "manga" ? "on" : ""}">${label}</a>`).join("")}</div>`;
  const sub = `<div class="msub">${MSUB.map(([h, n]) => `<a href="${h}" class="${cur === h ? "on" : ""}">${n}${h === "#/manga/updates" && MG.newCount ? ` <span class="badge">${MG.newCount}</span>` : ""}</a>`).join("")}<span class="grow"></span>${extra}</div>`;
  return `<h1>Read</h1>${tabs}${sub}`;
}

// A small modal for dialogs (categories, confirmations, forms).
function mDialog(title, body, buttons = [["Close", null]]) {
  return new Promise(res => {
    const d = document.createElement("div"); d.className = "mdlg";
    d.innerHTML = `<div class="box"><h3>${esc(title)}</h3><div class="body">${body}</div><div class="row" style="justify-content:flex-end;margin-top:14px">${buttons.map(([l, , pri], i) => `<button data-b="${i}" class="${pri ? "pri" : ""}">${esc(l)}</button>`).join("")}</div></div>`;
    document.body.append(d);
    const close = v => { d.remove(); res(v); };
    d.onclick = e => { if (e.target === d) close(null); };
    $$("[data-b]", d).forEach(b => b.onclick = async () => { const fn = buttons[+b.dataset.b][1]; const v = fn ? await fn(d) : null; if (v !== false) close(v ?? true); });
    const f = $("input,textarea", d); if (f) f.focus();
    d.addEventListener("keydown", e => { if (e.key === "Escape") close(null); });
  });
}

// Long-press (touch or mouse) opens selection, like Mihon.
function onLongPress(root, sel, fn) {
  let t = null, x = 0, y = 0;
  root.addEventListener("pointerdown", e => {
    const el = e.target.closest(sel); if (!el || e.button > 0) return;
    x = e.clientX; y = e.clientY; clearTimeout(t);
    t = setTimeout(() => { t = null; el.dataset.lp = "1"; fn(el); }, 480);
  });
  const stop = e => { if (t && (e.type !== "pointermove" || Math.hypot(e.clientX - x, e.clientY - y) > 10)) { clearTimeout(t); t = null; } };
  ["pointerup", "pointercancel", "pointermove", "pointerleave"].forEach(ev => root.addEventListener(ev, stop));
  root.addEventListener("contextmenu", e => { const el = e.target.closest(sel); if (el) { e.preventDefault(); fn(el); } });
}
const wasLong = el => { if (el?.dataset.lp) { delete el.dataset.lp; return true; } return false; };

// Selection bar shared by the library, chapters and updates.
function selBar(html) {
  let b = $("#mselbar");
  if (!html) { b?.remove(); document.body.classList.remove("msel"); return; }
  if (!b) { b = document.createElement("div"); b.id = "mselbar"; b.className = "selbar"; document.body.append(b); }
  b.innerHTML = html; document.body.classList.add("msel");
}

function mangaRoute(tok, r) {
  if (MG.poll) { clearInterval(MG.poll); MG.poll = null; }
  if (!r.startsWith("#/manga/m/")) MG.chSel = null;
  if (r !== "#/manga") MG.sel = null;
  selBar(null);
  if (r === "#/manga") return mLibrary(tok);
  if (r === "#/manga/updates") return mUpdates(tok);
  if (r === "#/manga/history") return mHistory(tok);
  if (r === "#/manga/browse") return mBrowse(tok);
  if (r === "#/manga/search") return mGlobalSearch(tok);
  if (r === "#/manga/ext") return mExt(tok);
  if (r.startsWith("#/manga/src/")) return mSource(tok, decodeURIComponent(r.split("/")[3]));
  if (r.startsWith("#/manga/m/")) return mManga(tok, +r.split("/")[3]);
  if (r.startsWith("#/manga/migrate/")) return mMigrate(tok, +r.split("/")[3]);
  location.hash = "#/manga";
}

async function refreshNewCount() {
  try { const u = await api("/api/manga/updates"); MG.newCount = u.list.filter(x => !x.read).length; } catch {}
}

// ======================= Library =======================
const SORTS = [["read", "Last read"], ["update", "New chapters"], ["unread", "Unread count"], ["title", "Title"], ["added", "Date added"], ["latest", "Latest chapter"], ["total", "Total chapters"]];
const FILTERS = [["unread", "Unread"], ["downloaded", "Downloaded"], ["started", "Started"], ["completed", "Completed"], ["following", "Auto-download on"]];

async function mLibrary(tok) {
  const d = await api("/api/manga/library");
  if (!live(tok)) return;
  MG.lib = d;
  refreshNewCount();
  const q = (params().get("q") || "").trim().toLowerCase();
  let cat = mp("cat", "all");
  if (cat !== "all" && cat !== "none" && !d.cats.some(c => c.id === cat)) cat = "all";
  const uncategorised = d.manga.filter(m => !m.cats.length).length;
  const filt = mp("filters", {});
  let list = d.manga.filter(m => {
    if (cat === "none" && m.cats.length) return false;
    if (typeof cat === "number" && !m.cats.includes(cat)) return false;
    if (q && !(m.title.toLowerCase().includes(q) || m.author.toLowerCase().includes(q))) return false;
    if (filt.unread && !m.unread) return false;
    if (filt.downloaded && !m.downloaded) return false;
    if (filt.started && !(m.last_read || m.started)) return false;
    if (filt.completed && m.status !== "Completed") return false;
    if (filt.following && !m.follow) return false;
    return true;
  });
  const key = { read: m => m.last_read, update: m => m.last_update, unread: m => m.unread, title: m => m.title.toLowerCase(), added: m => m.fav_at, latest: m => m.latest_chapter, total: m => m.total }[mp("sort", "read")] || (m => m.last_read);
  const dir = mp("dir", mp("sort", "read") === "title" ? 1 : -1);
  list.sort((a, b) => { const x = key(a), y = key(b); return (x > y ? 1 : x < y ? -1 : 0) * dir || a.title.localeCompare(b.title); });
  const nf = Object.values(filt).filter(Boolean).length;
  const chips = [["all", `All <i>${d.manga.length}</i>`], ...d.cats.map(c => [c.id, `${esc(c.name)} <i>${c.count}</i>`]), ...(d.cats.length && uncategorised ? [["none", `No category <i>${uncategorised}</i>`]] : [])];
  const disp = mp("display", "grid");
  view.innerHTML = mHead("#/manga", `<button class="sm" id="mupd" title="Check for new chapters">${MICON.refresh} Update</button><a href="#/manga/browse"><button class="sm pri">${MICON.search} Find manga</button></a>`) +
    `<div class="mtool">
      ${d.cats.length ? `<div class="chips mcats">${chips.map(([k, l]) => `<span class="chip ${String(k) === String(cat) ? "on" : ""}" data-cat="${k}">${l}</span>`).join("")}</div>` : ""}
      <span class="grow"></span>
      <input id="mlq" type="search" placeholder="Filter your library…" value="${esc(q)}" style="width:200px">
      <button class="sm ${nf ? "on2" : ""}" id="mfilt">${MICON.filter} Filter${nf ? ` · ${nf}` : ""}</button>
      <button class="sm" id="msort">${MICON.sort} ${esc(SORTS.find(s => s[0] === mp("sort", "read"))?.[1] || "Sort")} ${dir > 0 ? "↑" : "↓"}</button>
      <button class="sm" id="mdisp">${MICON.grid}</button>
      <button class="sm icon" id="mlmore" title="More">${MICON.more}</button>
    </div>
    <div id="mupdbanner"></div>
    ${!d.manga.length ? `<div class="empty"><b>Your manga library is empty</b>Find manga in <a href="#/manga/browse" style="color:var(--ac)">Browse</a> — the built-in sources, a site you add by its address, or your own folder — and tap ♡ to keep it here.<br><br><label class="btnlike"><input type="file" id="mbak0" accept=".tachibk,.gz,.proto" hidden><span class="sm" style="display:inline-block;background:var(--p2);padding:8px 14px;border-radius:10px;cursor:pointer">Coming from Mihon? Import your backup</span></label></div>`
      : !list.length ? `<div class="empty"><b>Nothing matches</b>Try another category or turn filters off.</div>`
      : disp === "list" ? `<div class="list mlist">${list.map(mRow).join("")}</div>` : `<div class="mgrid ${disp === "compact" ? "compact" : ""}">${list.map(mCard).join("")}</div>`}`;
  $$("[data-cat]").forEach(c => c.onclick = () => { const v = c.dataset.cat; setMP("cat", v === "all" || v === "none" ? v : +v); route(); });
  let lqT; $("#mlq").oninput = e => { clearTimeout(lqT); lqT = setTimeout(() => { const np = new URLSearchParams(); if (e.target.value) np.set("q", e.target.value); history.replaceState(null, "", "#/manga" + (np.toString() ? "?" + np : "")); route(); setTimeout(() => { const i = $("#mlq"); if (i) { i.focus(); i.setSelectionRange(i.value.length, i.value.length); } }, 0); }, 250); };
  $("#mfilt").onclick = e => { e.stopPropagation(); popMenu($("#mfilt"), [...FILTERS.map(([k, l]) => [`${filt[k] ? "☑" : "☐"} ${l}`, () => { filt[k] = !filt[k]; setMP("filters", filt); route(); }]), ...(nf ? [["✕ Clear filters", () => { setMP("filters", {}); route(); }]] : [])]); };
  $("#msort").onclick = e => { e.stopPropagation(); popMenu($("#msort"), [...SORTS.map(([k, l]) => [`${mp("sort", "read") === k ? "● " : "○ "}${l}`, () => { setMP("sort", k); setMP("dir", k === "title" ? 1 : -1); route(); }]), [dir > 0 ? "↓ Descending" : "↑ Ascending", () => { setMP("dir", -dir); route(); }]]); };
  $("#mdisp").onclick = e => { e.stopPropagation(); popMenu($("#mdisp"), [["▦ Covers", () => { setMP("display", "grid"); route(); }], ["▪ Compact covers", () => { setMP("display", "compact"); route(); }], ["☰ List", () => { setMP("display", "list"); route(); }],
    [`${mp("bUnread", true) ? "☑" : "☐"} Unread badge`, () => { setMP("bUnread", !mp("bUnread", true)); route(); }], [`${mp("bDl", true) ? "☑" : "☐"} Downloaded badge`, () => { setMP("bDl", !mp("bDl", true)); route(); }], [`${mp("bGo", true) ? "☑" : "☐"} “Continue reading” button`, () => { setMP("bGo", !mp("bGo", true)); route(); }]]); };
  $("#mlmore").onclick = e => { e.stopPropagation(); popMenu($("#mlmore"), [["☑ Select…", () => { MG.sel = new Set(); drawLibSel(); }], ["🗂 Edit categories", editCats], ["⚙ Manga settings", () => location.hash = "#/settings?s=manga"], ["🧩 Sources & extensions", () => location.hash = "#/manga/ext"], ["⇪ Import a Mihon backup…", () => { const i = document.createElement("input"); i.type = "file"; i.accept = ".tachibk,.gz,.proto"; i.onchange = () => i.files[0] && mihonImport(i.files[0]); i.click(); }]]); };
  if ($("#mbak0")) $("#mbak0").onchange = e => { const f = e.target.files[0]; if (f) mihonImport(f); };
  $("#mupd").onclick = async () => { const r = await post("/api/manga/updates/run", typeof cat === "number" ? { cat } : {}); if (!r.started) toast("Already checking"); watchUpdate(tok); };
  const grid = $(".mgrid") || $(".mlist");
  if (grid) {
    grid.addEventListener("click", e => {
      const go = e.target.closest("[data-go]"); const c = e.target.closest("[data-mid]"); if (!c) return;
      if (wasLong(c)) return;
      if (MG.sel) { toggleLibSel(+c.dataset.mid); return; }
      if (go) { e.stopPropagation(); continueManga(+c.dataset.mid); return; }
      location.hash = "#/manga/m/" + c.dataset.mid;
    });
    onLongPress(grid, "[data-mid]", el => { if (!MG.sel) MG.sel = new Set(); toggleLibSel(+el.dataset.mid); });
  }
  if (MG.sel) drawLibSel();
  if (d.updating) watchUpdate(tok);
}

function mCard(m) {
  const b = [];
  if (mp("bUnread", true) && m.unread) b.push(`<span>${m.unread}</span>`);
  if (mp("bDl", true) && m.downloaded) b.push(`<span class="dl">${m.downloaded}</span>`);
  return `<div class="mc ${MG.sel?.has(m.id) ? "picked" : ""}" data-mid="${m.id}" title="${esc(m.title)}"><div class="ci">${coverBox(mCoverUrl(m.id), m.title)}
    ${b.length ? `<div class="bd">${b.join("")}</div>` : ""}${m.new ? `<span class="nw">NEW</span>` : ""}
    ${mp("bGo", true) && m.total ? `<button class="go" data-go title="Continue reading">${MICON.play}</button>` : ""}</div>
    <div class="cn">${esc(m.title)}</div><div class="cs">${esc(m.src_name)}${m.status ? " · " + esc(m.status) : ""}</div></div>`;
}
function mRow(m) {
  return `<div class="li ${MG.sel?.has(m.id) ? "picked" : ""}" data-mid="${m.id}" style="cursor:pointer"><div class="uc">${coverBox(mCoverUrl(m.id), "")}</div>
    <div class="tt"><b>${esc(m.title)}</b><span>${esc(m.src_name)} · ${m.total} chapters${m.unread ? ` · ${m.unread} unread` : ""}${m.downloaded ? ` · ${m.downloaded} saved` : ""}${m.last_read ? ` · read ${ago(m.last_read)}` : ""}</span></div>
    ${m.new ? `<span class="st queued">NEW</span>` : ""}${mp("bGo", true) && m.total ? `<button class="sm" data-go>${MICON.play}</button>` : ""}</div>`;
}
function toggleLibSel(id) { MG.sel.has(id) ? MG.sel.delete(id) : MG.sel.add(id); if (!MG.sel.size) MG.sel = null; $$("[data-mid]").forEach(c => c.classList.toggle("picked", !!MG.sel?.has(+c.dataset.mid))); drawLibSel(); }
function drawLibSel() {
  if (!MG.sel) { selBar(null); return; }
  const n = MG.sel.size, ids = [...MG.sel];
  selBar(`<b>${n} selected</b><span class="grow"></span>
    <button class="sm" data-a="all">Select all</button><button class="sm" data-a="read">✓ Mark read</button><button class="sm" data-a="unread">↺ Mark unread</button>
    <button class="sm" data-a="download">⬇ Download unread</button><button class="sm" data-a="cats">🗂 Categories</button><button class="sm" data-a="remove" style="color:var(--er)">✕ Remove</button><button class="sm icon" data-a="close">${MICON.x}</button>`);
  $$("#mselbar [data-a]").forEach(b => b.onclick = async () => {
    const a = b.dataset.a;
    if (a === "close") { MG.sel = null; drawLibSel(); route(); return; }
    if (a === "all") { $$("[data-mid]").forEach(c => MG.sel.add(+c.dataset.mid)); route(); return; }
    if (a === "cats") { await pickCats(ids, null); MG.sel = null; route(); return; }
    if (a === "remove" && !confirm(`Remove ${n} from your library? Downloaded chapters stay on disk until you delete them.`)) return;
    try { const r = await post("/api/manga/bulk", { manga: ids, action: a }); toast(a === "download" ? `Downloading ${r.done} chapters` : "Done"); } catch (e) { toast(e.message, 5000); }
    MG.sel = null; route();
  });
}

async function watchUpdate(tok) {
  const box = $("#mupdbanner"); if (!box) return;
  const draw = st => {
    if (!st.running) {
      box.innerHTML = st.total ? `<div class="banner">✓ Checked ${st.total} — ${st.found ? `<b>${st.found} new chapter${st.found > 1 ? "s" : ""}</b> · <a href="#/manga/updates" style="color:var(--ac)">see Updates</a>` : "no new chapters"}${st.errors.length ? ` · <span class="err">${st.errors.length} couldn't be checked</span> <button class="sm" id="muperr">Why?</button>` : ""}</div>` : "";
      const w = $("#muperr"); if (w) w.onclick = () => mDialog("Couldn't check these", `<div class="log">${st.errors.map(e => `<div><b>${esc(e.title)}</b> — ${esc(e.error)}</div>`).join("")}</div>`);
      return false;
    }
    box.innerHTML = `<div class="banner"><span class="spin"></span> Checking for new chapters… ${st.done}/${st.total}${st.current ? ` · ${esc(st.current)}` : ""}${st.found ? ` · <b>${st.found} new</b>` : ""}</div>`;
    return true;
  };
  const step = async () => { if (!live(tok)) return; const u = await api("/api/manga/updates").catch(() => null); if (!u || !live(tok)) return; if (draw(u.state)) setTimeout(step, 1200); else if (u.state.found) { refreshNewCount(); } };
  step();
}

async function continueManga(id) {
  const d = await api(`/api/manga/m/${id}`).catch(e => { toast(e.message); return null; }); if (!d) return;
  const next = resumeChapter(d.chapters);
  if (next) mOpenChapter(next.id); else toast("No chapters yet");
}
function resumeChapter(ch) {
  const started = ch.filter(c => !c.read && c.position > 0).sort((a, b) => b.last_read - a.last_read)[0];
  if (started) return started;
  const last = ch.map(c => c.read).lastIndexOf(true);
  return ch.slice(last + 1).find(c => !c.read) || ch.find(c => !c.read) || ch[0];
}

// ---------- categories ----------
async function editCats() {
  const draw = async box => {
    const cats = await api("/api/manga/cats");
    $(".body", box).innerHTML = `<div class="row" style="margin-bottom:10px"><input id="mcn" class="grow" placeholder="New category name"><button class="pri" id="mcadd">Add</button></div>
      ${cats.length ? `<div class="list">${cats.map((c, i) => `<div class="li"><div class="tt"><b>${esc(c.name)}</b><span>${c.count} manga</span></div>
        <button class="sm" data-up="${c.id}" ${i ? "" : "disabled"}>↑</button><button class="sm" data-dn="${c.id}" ${i < cats.length - 1 ? "" : "disabled"}>↓</button>
        <button class="sm" data-rn="${c.id}" data-name="${esc(c.name)}">Rename</button><button class="sm" data-del="${c.id}" style="color:var(--er)">Delete</button></div>`).join("")}</div>`
        : `<div class="mu">No categories yet. Categories are tabs in your library, like “Reading”, “Plan to read” or “Finished”.</div>`}`;
    const add = async () => { const n = $("#mcn").value.trim(); if (!n) return; await post("/api/manga/cats", { name: n }); draw(box); };
    $("#mcadd").onclick = add; $("#mcn").onkeydown = e => { if (e.key === "Enter") add(); };
    $$("[data-up]", box).forEach(b => b.onclick = async () => { await post(`/api/manga/cats/${b.dataset.up}`, { move: -1 }); draw(box); });
    $$("[data-dn]", box).forEach(b => b.onclick = async () => { await post(`/api/manga/cats/${b.dataset.dn}`, { move: 1 }); draw(box); });
    $$("[data-rn]", box).forEach(b => b.onclick = async () => { const n = prompt("New name", b.dataset.name); if (n?.trim()) { await post(`/api/manga/cats/${b.dataset.rn}`, { name: n.trim() }); draw(box); } });
    $$("[data-del]", box).forEach(b => b.onclick = async () => { if (confirm("Delete this category? The manga in it stay in your library.")) { await api(`/api/manga/cats/${b.dataset.del}`, { method: "DELETE" }); draw(box); } });
    $("#mcn").focus();
  };
  const p = mDialog("Categories", `<span class="spin"></span>`, [["Done", null, true]]);
  setTimeout(() => { const box = $(".mdlg:last-of-type"); if (box) draw(box); }, 0);
  await p; route();
}
async function pickCats(mangaIds, current) {
  const cats = await api("/api/manga/cats");
  if (!cats.length) { if (confirm("You have no categories yet. Make one now?")) await editCats(); return null; }
  const cur = new Set(current || []);
  return mDialog("Set categories", `<div class="mu" style="margin-bottom:8px">Pick the tabs ${mangaIds.length > 1 ? `these ${mangaIds.length} manga go` : "this manga goes"} in.</div>
    ${cats.map(c => `<label class="toggle"><input type="checkbox" value="${c.id}" ${cur.has(c.id) ? "checked" : ""}> ${esc(c.name)}</label>`).join("")}`,
    [["Cancel", null], ["OK", async box => { const ids = $$("input:checked", box).map(i => +i.value); await post("/api/manga/cats/assign", { manga: mangaIds, cats: ids }); return ids; }, true]]);
}

// ======================= Updates =======================
async function mUpdates(tok) {
  const d = await api("/api/manga/updates");
  if (!live(tok)) return;
  MG.newCount = d.list.filter(x => !x.read).length;
  const groups = []; let last = null;
  for (const u of d.list) { const day = fmtDay(u.at); if (day !== last) { groups.push([day, []]); last = day; } groups.at(-1)[1].push(u); }
  const every = d.every ? `every ${d.every >= 24 ? (d.every / 24) + " day" + (d.every > 24 ? "s" : "") : d.every + " h"}` : "only when you ask";
  view.innerHTML = mHead("#/manga/updates", `<button class="sm" id="muclear" ${d.list.length ? "" : "disabled"}>Clear list</button><button class="sm pri" id="murun">${MICON.refresh} Check now</button>`) +
    `<div class="mu" style="font-size:13px;margin:-6px 2px 10px">Last checked ${d.last ? ago(d.last) : "never"} · checks ${every} · <a href="#/settings?s=manga" style="color:var(--ac)">change</a></div>
    <div id="mupdbanner"></div>
    ${d.list.length ? `<div class="list" id="mul">${groups.map(([day, list]) => `<div class="updday">${esc(day)}</div>${list.map(uRow).join("")}`).join("")}</div>`
      : `<div class="empty"><b>No new chapters</b>When manga in your library get new chapters, they show up here.</div>`}`;
  $("#murun").onclick = async () => { const r = await post("/api/manga/updates/run", {}); if (!r.started) toast("Already checking"); watchUpdate(tok); };
  $("#muclear").onclick = async () => { await post("/api/manga/updates/clear"); route(); };
  const l = $("#mul");
  if (l) {
    l.addEventListener("click", e => {
      const b = e.target.closest("[data-udl]"); if (b) { e.stopPropagation(); chapterDlClick(+b.dataset.udl, b, () => route()); return; }
      const m = e.target.closest("[data-uman]"); if (m) { e.stopPropagation(); location.hash = "#/manga/m/" + m.dataset.uman; return; }
      const r = e.target.closest("[data-ucid]"); if (r && !wasLong(r)) mOpenChapter(+r.dataset.ucid);
    });
    onLongPress(l, "[data-ucid]", el => popMenu(el, [
      ["✓ Mark read", async () => { await post("/api/manga/chapters", { ids: [+el.dataset.ucid], action: "read" }); route(); }],
      ["↺ Mark unread", async () => { await post("/api/manga/chapters", { ids: [+el.dataset.ucid], action: "unread" }); route(); }],
      ["⬇ Download", async () => { await post("/api/manga/chapters", { ids: [+el.dataset.ucid], action: "download" }); route(); }],
      ["✕ Remove from this list", async () => { await post("/api/manga/chapters", { ids: [+el.dataset.ucid], action: "seen" }); route(); }],
    ]));
  }
  if (d.state.running) watchUpdate(tok);
  if (d.list.some(u => u.status === "queued" || u.status === "downloading")) MG.poll = setInterval(() => { if (live(tok) && !document.hidden) mUpdates(tok); }, 2500);
}
function uRow(u) {
  return `<div class="urow ${u.read ? "read" : ""}" data-ucid="${u.id}"><div class="uc" data-uman="${u.manga}">${coverBox(mCoverUrl(u.manga), "")}</div>
    <div class="ut"><b>${esc(u.manga_title)}</b><span>${u.bookmark ? "🔖 " : ""}${esc(u.title)}${u.position > 0 && !u.read ? ` · page ${Math.floor(u.position / 1000) + 1}` : ""}</span></div>
    ${dlButton({ id: u.id, status: u.status, error: u.error }, "data-udl")}</div>`;
}

// ======================= History =======================
async function mHistory(tok) {
  const d = await api("/api/manga/history");
  if (!live(tok)) return;
  const q = (params().get("q") || "").toLowerCase();
  const list = d.list.filter(h => !q || h.manga_title.toLowerCase().includes(q));
  const groups = []; let last = null;
  for (const h of list) { const day = fmtDay(h.at); if (day !== last) { groups.push([day, []]); last = day; } groups.at(-1)[1].push(h); }
  view.innerHTML = mHead("#/manga/history", `<button class="sm" id="mhclear" ${d.list.length ? "" : "disabled"}>Clear history</button>`) +
    (list.length ? `<div class="list" id="mhl">${groups.map(([day, l]) => `<div class="updday">${esc(day)}</div>${l.map(h => `<div class="urow" data-hman="${h.manga}">
      <div class="uc">${coverBox(mCoverUrl(h.manga), "")}</div>
      <div class="ut"><b>${esc(h.manga_title)}</b><span>${esc(h.title)}${h.read ? " · finished" : h.position > 0 ? ` · page ${Math.floor(h.position / 1000) + 1}` : ""} · ${new Date(h.at * 1000).toLocaleTimeString(undefined, { hour: "2-digit", minute: "2-digit" })}</span></div>
      <button class="sm pri" data-hgo="${h.next?.id || h.id}" title="${esc(h.next ? "Next: " + h.next.title : "Continue")}">${MICON.play} ${h.next ? "Next" : h.read ? "Again" : "Continue"}</button>
      <button class="sm icon" data-hdel="${h.manga}" title="Remove from history">${MICON.x}</button></div>`).join("")}`).join("")}</div>`
      : `<div class="empty"><b>Nothing read yet</b>Chapters you read show up here, so you can pick up where you left off.</div>`);
  $("#mhclear").onclick = async () => { if (confirm("Clear your whole reading history? Read marks stay.")) { await post("/api/manga/history/remove", { all: true }); route(); } };
  const l = $("#mhl"); if (!l) return;
  l.addEventListener("click", async e => {
    const g = e.target.closest("[data-hgo]"); if (g) { e.stopPropagation(); mOpenChapter(+g.dataset.hgo); return; }
    const x = e.target.closest("[data-hdel]"); if (x) { e.stopPropagation(); await post("/api/manga/history/remove", { manga: +x.dataset.hdel }); route(); return; }
    const r = e.target.closest("[data-hman]"); if (r) location.hash = "#/manga/m/" + r.dataset.hman;
  });
}

// ======================= Browse =======================
async function loadSources(force) {
  if (!MG.sources || force) MG.sources = await api("/api/manga/sources");
  return MG.sources;
}
const srcIcon = s => s.kind === "local" ? `<div class="si">📁</div>` : `<div class="si">${esc((s.name || "?")[0].toUpperCase())}${s.icon ? `<img src="${esc(s.icon)}" alt="" loading="lazy" referrerpolicy="no-referrer" onerror="this.remove()">` : ""}</div>`;

async function mBrowse(tok) {
  const d = await loadSources(true);
  if (!live(tok)) return;
  const show18 = S.settings?.manga_nsfw;
  const all = d.sources.filter(s => show18 || !s.nsfw);
  const on = all.filter(s => s.enabled), off = all.filter(s => !s.enabled);
  const pinned = on.filter(s => s.pinned), rest = on.filter(s => !s.pinned);
  const row = s => `<div class="srcrow" data-msrc="${esc(s.id)}">${srcIcon(s)}<div class="sn"><b>${esc(s.name)} ${s.lang ? `<span class="lng">${esc(s.lang)}</span>` : ""} ${s.nsfw ? `<span class="n18">18+</span>` : ""}</b>
    <span>${esc(s.about || (s.template ? "Site you added · " + s.template : s.origin === "builtin" ? "Built in" : "Installed"))}</span></div>
    ${s.has_latest ? `<button class="sm" data-latest="${esc(s.id)}">Latest</button>` : ""}<button class="sm icon" data-smore="${esc(s.id)}">${MICON.more}</button></div>`;
  view.innerHTML = mHead("#/manga/browse", `<a href="#/manga/ext"><button class="sm">🧩 Sources & extensions</button></a>`) +
    `<div class="addbar"><input id="mgq" class="grow" placeholder="Search every source…" style="min-width:180px"><button class="pri" id="mggo">${MICON.search} Search</button></div>
     <div class="addbar"><input id="mlink" class="grow" placeholder="…or paste a link to a manga from any site" style="min-width:180px"><button id="mlinkgo">Open link</button></div>
     ${pinned.length ? `<h2>Pinned</h2><div class="list">${pinned.map(row).join("")}</div>` : ""}
     <h2>Sources <a class="more" href="#/manga/ext">＋ Add a site</a></h2>
     <div class="list">${rest.map(row).join("")}</div>
     ${all.length <= 2 ? `<div class="panel" style="margin-top:14px"><b>Want more sources?</b><div class="mu" style="font-size:13.5px;margin:4px 0 10px">Paste the address of a manga site you use — Lumen recognises the common site layouts and sets it up for you. Or add a list of sources someone shares.</div><a href="#/manga/ext"><button class="pri">＋ Add a site</button></a> <a href="#/manga/ext?tab=lists"><button>Add a source list</button></a></div>` : ""}
     ${off.length ? `<h2>Turned off</h2><div class="list" style="opacity:.6">${off.map(row).join("")}</div>` : ""}
     ${S.who.local ? `<div class="mu" style="font-size:12.5px;margin-top:14px">Your own manga: put folders in <b>${esc(d.sources.find(s => s.kind === "local")?.base || "Local manga")}</b> (one folder per manga, chapters as CBZ files or folders of pictures), or <a href="#" id="mimp" style="color:var(--ac)">import a folder from elsewhere</a>.</div>` : ""}`;
  const gs = () => { const q = $("#mgq").value.trim(); if (q) location.hash = "#/manga/search?q=" + encodeURIComponent(q); };
  $("#mggo").onclick = gs; $("#mgq").onkeydown = e => { if (e.key === "Enter") gs(); };
  const link = async () => {
    const u = $("#mlink").value.trim(); if (!/^https?:\/\//i.test(u)) { toast("Paste a link that starts with https://"); return; }
    const b = $("#mlinkgo"); b.disabled = true; b.innerHTML = `<span class="spin"></span> Reading…`;
    try { const r = await post("/api/manga/link", { url: u }); location.hash = "#/manga/m/" + r.id; } catch (e) { toast(e.message, 6000); b.disabled = false; b.textContent = "Open link"; }
  };
  $("#mlinkgo").onclick = link; $("#mlink").onkeydown = e => { if (e.key === "Enter") link(); };
  if ($("#mimp")) $("#mimp").onclick = async e => { e.preventDefault(); const f = prompt("Folder with your manga or comics (e.g. C:\\Users\\you\\Comics)"); if (!f) return; try { const r = await post("/api/read/import", { section: "manga", folder: f }); toast(`Added ${r.added} chapters`); location.hash = "#/manga"; } catch (x) { toast(x.message, 5000); } };
  view.querySelectorAll(".list").forEach(l => l.addEventListener("click", e => {
    const lt = e.target.closest("[data-latest]"); if (lt) { e.stopPropagation(); location.hash = `#/manga/src/${encodeURIComponent(lt.dataset.latest)}?mode=latest`; return; }
    const m = e.target.closest("[data-smore]"); if (m) { e.stopPropagation(); srcMenu(d.sources.find(s => s.id === m.dataset.smore), m); return; }
    const r = e.target.closest("[data-msrc]"); if (r) location.hash = `#/manga/src/${encodeURIComponent(r.dataset.msrc)}`;
  }));
}

function srcMenu(s, anchor) {
  if (!s) return;
  const set = async b => { await post(`/api/manga/sources/${encodeURIComponent(s.id)}`, b); MG.sources = null; route(); };
  const opts = [[s.pinned ? "📌 Unpin" : "📌 Pin to the top", () => set({ pinned: !s.pinned })], [s.enabled ? "⏻ Turn off" : "⏻ Turn on", () => set({ enabled: !s.enabled })]];
  if (s.kind !== "local") {
    if (s.base) opts.push(["🌐 Open the site", () => open(s.base, "_blank")]);
    opts.push(["✎ Change address…", async () => { const b = prompt("The site moved? Its new address:", s.base); if (b == null) return; await set({ base: b.trim() }); toast(b.trim() ? "Address changed" : "Back to the original address"); }]);
    opts.push(["⤓ Save its rules (JSON)", () => { location.href = `/api/manga/export-source/${encodeURIComponent(s.id)}`; }]);
    if (s.origin !== "builtin") opts.push(["✕ Remove source", async () => { if (!confirm(`Remove “${s.name}”? Manga you have from it stay in your library (migrate them to another source to keep updating).`)) return; await api(`/api/manga/sources/${encodeURIComponent(s.id)}`, { method: "DELETE" }); MG.sources = null; route(); }, true]);
  }
  popMenu(anchor, opts);
}

// ---------- one source: Popular / Latest / Search ----------
function resultCard(x) {
  return `<div class="mc" data-url="${esc(x.url)}" data-mtitle="${esc(x.title)}" data-cover="${esc(x.cover_src || "")}" ${x.id ? `data-id="${x.id}"` : ""}><div class="ci">${coverBox(x.cover, x.title)}${x.in_library ? `<span class="lib">♥ In library</span>` : ""}</div><div class="cn">${esc(x.title)}</div></div>`;
}
async function openResult(src, el) {
  if (el.dataset.id) { location.hash = "#/manga/m/" + el.dataset.id; return; }
  el.style.opacity = .6;
  try { const r = await post("/api/manga/open", { src, url: el.dataset.url, title: el.dataset.mtitle, cover: el.dataset.cover }); el.dataset.id = r.id; location.hash = "#/manga/m/" + r.id; }
  catch (e) { toast(e.message, 5000); el.style.opacity = 1; }
}
async function mSource(tok, id) {
  const p = params(), q = p.get("q") || "", src0 = (await loadSources()).sources.find(s => s.id === id);
  if (!live(tok)) return;
  if (!src0) { view.innerHTML = `<div class="empty"><b>That source isn't installed</b><a href="#/manga/browse">Back to Browse</a></div>`; return; }
  const mode = q ? "search" : (p.get("mode") || (src0.has_popular ? "popular" : "latest"));
  const key = `${id}|${mode}|${q}`;
  const tabs = [["popular", "Popular", src0.has_popular], ["latest", "Latest", src0.has_latest]].filter(t => t[2]);
  view.innerHTML = `<div class="row" style="margin-bottom:6px"><a href="#/manga/browse" class="mu">‹ Browse</a></div>
    <div class="row" style="margin-bottom:12px">${srcIcon(src0)}<h1 style="margin:0">${esc(src0.name)}</h1>${src0.base && src0.kind !== "local" ? `<a href="${esc(src0.base)}" target="_blank" class="mu" style="font-size:13px">${esc(src0.base.replace(/^https?:\/\//, ""))} ↗</a>` : ""}</div>
    <div class="mtool"><div class="seg">${tabs.map(([k, l]) => `<button data-mode="${k}" class="${mode === k ? "on" : ""}">${l}</button>`).join("")}</div>
      ${src0.has_search ? `<input id="msq" type="search" class="grow" placeholder="Search ${esc(src0.name)}…" value="${esc(q)}" style="min-width:160px;max-width:380px"><button id="msgo">${MICON.search}</button>` : ""}
      <span class="grow"></span><button class="sm" id="msel">☑ Select</button></div>
    <div class="mgrid" id="mres"></div><div id="mmore" style="padding:20px;text-align:center"></div>`;
  $$("[data-mode]").forEach(b => b.onclick = () => location.hash = `#/manga/src/${encodeURIComponent(id)}?mode=${b.dataset.mode}`);
  const go = () => { const v = $("#msq").value.trim(); location.hash = `#/manga/src/${encodeURIComponent(id)}` + (v ? `?q=${encodeURIComponent(v)}` : `?mode=${tabs[0]?.[0] || "popular"}`); };
  if ($("#msgo")) { $("#msgo").onclick = go; $("#msq").onkeydown = e => { if (e.key === "Enter") go(); }; }
  const st = MG.browse.get(key) || { items: [], page: 0, next: true, y: 0 };
  MG.browse.set(key, st);
  const grid = $("#mres"), more = $("#mmore");
  let busy = false, picked = null;
  const drawMore = err => {
    more.innerHTML = err ? `<div class="err" style="margin-bottom:8px">${errHtml(err)}</div><button id="mretry">Try again</button>${src0.base ? ` <a href="${esc(src0.base)}" target="_blank"><button>Open the site</button></a>` : ""}`
      : busy ? `<span class="spin"></span>` : st.next ? `<button id="mload">Load more</button>` : st.items.length ? `<span class="mu">That's everything</span>` : `<div class="empty"><b>Nothing found</b>${q ? "Try other words." : ""}</div>`;
    const b = $("#mload") || $("#mretry"); if (b) b.onclick = load;
    wireChecks(more);
  };
  const load = async () => {
    if (busy || !st.next || !live(tok)) return; busy = true; drawMore();
    try {
      const r = await api(`/api/manga/src/${encodeURIComponent(id)}/browse?mode=${mode}&q=${encodeURIComponent(q)}&page=${st.page + 1}`);
      if (!live(tok)) return;
      const fresh = r.items.filter(x => !st.items.some(y => y.url === x.url));
      st.items.push(...fresh); st.page++; st.next = r.has_next && fresh.length > 0;
      grid.insertAdjacentHTML("beforeend", fresh.map(resultCard).join(""));
      busy = false; drawMore();
    } catch (e) { busy = false; drawMore(e.message); }
  };
  if (st.items.length) { grid.innerHTML = st.items.map(resultCard).join(""); drawMore(); setTimeout(() => scrollTo(0, st.y), 0); } else load();
  const io = new IntersectionObserver(es => { if (es.some(e => e.isIntersecting)) load(); }, { rootMargin: "600px" });
  io.observe(more);
  addEventListener("hashchange", () => { io.disconnect(); }, { once: true });
  addEventListener("scroll", function sv() { if (!live(tok)) { removeEventListener("scroll", sv); return; } st.y = scrollY; }, { passive: true });
  grid.addEventListener("click", e => {
    const c = e.target.closest(".mc"); if (!c || wasLong(c)) return;
    if (picked) { c.classList.toggle("picked"); picked = $$(".mc.picked", grid); drawPick(); return; }
    openResult(id, c);
  });
  const drawPick = () => {
    if (!picked) { selBar(null); return; }
    selBar(`<b>${picked.length} picked</b><span class="grow"></span><button class="sm" id="mpadd">♥ Add to library</button><button class="sm pri" id="mpdl">♥ Add & download all</button><button class="sm icon" id="mpx">${MICON.x}</button>`);
    $("#mpx").onclick = () => { picked = null; $$(".mc.picked", grid).forEach(c => c.classList.remove("picked")); drawPick(); };
    const add = async dl => {
      const list = picked; picked = null; selBar(`<span class="spin"></span> Adding ${list.length}…`);
      let n = 0;
      for (const c of list) {
        try {
          const r = await post("/api/manga/open", { src: id, url: c.dataset.url, title: c.dataset.mtitle, cover: c.dataset.cover, library: true });
          c.dataset.id = r.id; c.classList.remove("picked"); $(".ci", c).insertAdjacentHTML("beforeend", `<span class="lib">♥ In library</span>`);
          if (dl) { await api(`/api/manga/m/${r.id}`); await post(`/api/manga/m/${r.id}/download`, { what: "all" }); }
          n++;
        } catch (e) { toast(`${c.dataset.mtitle}: ${e.message}`, 5000); }
      }
      st.items.forEach(x => { const c = list.find(y => y.dataset.url === x.url); if (c) { x.in_library = true; x.id = +c.dataset.id; } });
      selBar(null); toast(`Added ${n} to your library${dl ? " — downloading" : ""}`);
    };
    $("#mpadd").onclick = () => add(false); $("#mpdl").onclick = () => add(true);
  };
  onLongPress(grid, ".mc", el => { if (!picked) picked = []; el.classList.add("picked"); picked = $$(".mc.picked", grid); drawPick(); });
  $("#msel").onclick = () => { picked = picked ? null : []; if (!picked) $$(".mc.picked", grid).forEach(c => c.classList.remove("picked")); drawPick(); toast(picked ? "Tap covers to pick them" : "", 1600); };
}

// ---------- search every source ----------
async function mGlobalSearch(tok) {
  const q = params().get("q") || "";
  const d = await loadSources(); if (!live(tok)) return;
  const list = d.sources.filter(s => s.enabled && s.has_search && (S.settings?.manga_nsfw || !s.nsfw));
  const lib = (MG.lib?.manga || []).filter(m => q && m.title.toLowerCase().includes(q.toLowerCase()));
  view.innerHTML = `<div class="row" style="margin-bottom:6px"><a href="#/manga/browse" class="mu">‹ Browse</a></div><h1>Search every source</h1>
    <div class="addbar"><input id="mgq" class="grow" value="${esc(q)}" placeholder="Title…"><button class="pri" id="mggo">${MICON.search} Search</button></div>
    <div id="mgsroot">${lib.length ? `<div class="gs"><h2>In your library</h2><div class="gstrip">${lib.map(m => `<div class="mc" data-mid="${m.id}"><div class="ci">${coverBox(mCoverUrl(m.id), m.title)}</div><div class="cn">${esc(m.title)}</div></div>`).join("")}</div></div>` : ""}
    ${list.map(s => `<div class="gs" data-gs="${esc(s.id)}"><h2>${esc(s.name)} <a class="more" href="#/manga/src/${encodeURIComponent(s.id)}?q=${encodeURIComponent(q)}">See all →</a></h2><div class="gstrip"><span class="spin"></span></div></div>`).join("")}</div>`;
  const go = () => { const v = $("#mgq").value.trim(); if (v) location.hash = "#/manga/search?q=" + encodeURIComponent(v); };
  $("#mggo").onclick = go; $("#mgq").onkeydown = e => { if (e.key === "Enter") go(); };
  $("#mgsroot").addEventListener("click", e => {
    const m = e.target.closest("[data-mid]"); if (m) { location.hash = "#/manga/m/" + m.dataset.mid; return; }
    const c = e.target.closest(".mc[data-url]"); if (c) openResult(c.closest("[data-gs]").dataset.gs, c);
  });
  if (!q) return;
  // a few at a time, results appear as each source answers
  const queue = list.slice(); const results = [];
  const worker = async () => {
    while (queue.length && live(tok)) {
      const s = queue.shift(); const box = $(`[data-gs="${CSS.escape(s.id)}"] .gstrip`);
      try {
        const r = await api(`/api/manga/src/${encodeURIComponent(s.id)}/browse?mode=search&q=${encodeURIComponent(q)}`);
        if (!live(tok) || !box) return;
        results.push([s.id, r.items.length]);
        box.innerHTML = r.items.length ? r.items.slice(0, 20).map(resultCard).join("") : `<span class="mu">No results</span>`;
      } catch (e) { if (box) { box.innerHTML = `<span class="err" style="font-size:13px">${errHtml(e.message)}</span>`; wireChecks(box); } }
    }
  };
  await Promise.all([worker(), worker(), worker(), worker()]);
  if (!live(tok)) return;
  // sources that found something go first
  const holder = $("#mgsroot"); if (!holder) return; [...$$("[data-gs]")].sort((a, b) => (results.find(r => r[0] === b.dataset.gs)?.[1] ? 1 : 0) - (results.find(r => r[0] === a.dataset.gs)?.[1] ? 1 : 0)).forEach(el => holder.append(el));
}

// ======================= A manga =======================
const CHSORT = [["source", "Source order"], ["num", "Chapter number"], ["date", "Upload date"]];
function dlButton(c, attr = "data-dl") {
  if (c.local) return "";
  const j = c.job;
  if (j && (j.status === "running" || j.status === "queued")) return `<button class="dlb" ${attr}="${c.id}" title="${j.status === "queued" ? "Waiting…" : esc(j.stage || "Downloading")}"><span class="ring ${j.status}" style="--p:${Math.round(j.progress || 0)}"></span></button>`;
  if (j && j.status === "paused") return `<button class="dlb" ${attr}="${c.id}" title="Paused">⏸</button>`;
  if (c.status === "done") return `<button class="dlb ok" ${attr}="${c.id}" title="Downloaded — read offline">${MICON.ok}</button>`;
  if (c.status === "error" || j?.status === "error") return `<button class="dlb er" ${attr}="${c.id}" title="${esc(c.error || j?.error || "Failed")} — tap to retry">${MICON.err}</button>`;
  if (c.status === "queued" || c.status === "downloading") return `<button class="dlb" ${attr}="${c.id}" title="Waiting…"><span class="ring queued" style="--p:0"></span></button>`;
  return `<button class="dlb" ${attr}="${c.id}" title="Download">${MICON.dl}</button>`;
}
async function chapterDlClick(id, btn, after) {
  const act = a => post("/api/manga/chapters", { ids: [id], action: a }).then(after).catch(e => toast(e.message, 5000));
  if (btn.classList.contains("ok")) { popMenu(btn, [["🗑 Delete download", () => act("delete"), true]]); return; }
  if (btn.querySelector(".ring") || btn.textContent.includes("⏸")) { popMenu(btn, [["✕ Cancel download", () => act("cancel"), true]]); return; }
  act("download");
}

async function mManga(tok, id) {
  const cachedM = MG.manga.get(id);
  if (cachedM) drawManga(tok, cachedM); else view.innerHTML = `<div class="row" style="margin-bottom:6px"><a href="javascript:history.back()" class="mu">‹ Back</a></div><div class="empty"><span class="spin"></span><br><br>Reading the manga's page…</div>`;
  let d;
  try { d = await api(`/api/manga/m/${id}`); } catch (e) { if (live(tok)) { view.innerHTML = `<div class="empty"><b>Couldn't open it</b>${errHtml(e.message)}<br><br><a href="#/manga">Back to the library</a></div>`; wireChecks(view); } return; }
  if (!live(tok)) return;
  MG.manga.set(id, d);
  drawManga(tok, d);
  if (d.warning) toast(`Couldn't refresh: ${d.warning}`, 6000);
}

function sortedChapters(d) {
  const f = mp("chfilt", {}), s = mp("chsort", "source"), dir = mp("chdir", -1);
  let list = d.chapters.filter(c => (!f.unread || !c.read) && (!f.downloaded || c.status === "done") && (!f.bookmark || c.bookmark));
  const k = s === "num" ? c => c.num ?? c.idx : s === "date" ? c => c.date || 0 : c => c.idx;
  return list.sort((a, b) => ((k(a) - k(b)) || (a.idx - b.idx)) * dir);
}

function drawManga(tok, d) {
  const id = d.id, isLocal = d.src === "local";
  d.chapters.forEach(c => c.local = isLocal || c.url.startsWith("file:"));
  const total = d.chapters.length, read = d.chapters.filter(c => c.read).length, saved = d.chapters.filter(c => c.status === "done").length;
  const next = resumeChapter(d.chapters);
  const started = d.chapters.some(c => c.read || c.position > 0);
  const f = mp("chfilt", {}), nf = Object.values(f).filter(Boolean).length;
  const genres = d.genres ? d.genres.split(",").map(g => g.trim()).filter(Boolean) : [];
  const list = sortedChapters(d);
  const y = scrollY, keep = MG.drawnManga === id;
  view.innerHTML = `<div class="row" style="margin-bottom:6px"><a href="javascript:history.back()" class="mu">‹ Back</a></div>
    <div class="mhead"><div class="ci">${coverBox(mCoverUrl(id) + (d.fetched_at ? "?v=" + d.fetched_at : ""), d.title)}</div>
      <div style="min-width:0;flex:1">
        <h1>${esc(d.title)}</h1>
        <div class="mu">${esc([d.author, d.artist && d.artist !== d.author ? d.artist : ""].filter(Boolean).join(" · ") || "Unknown author")}</div>
        <div class="mu" style="font-size:13.5px;margin-top:2px">${d.status ? `${esc(d.status)} · ` : ""}${esc(d.src_name)}${total ? ` · ${total} chapters · ${read} read · ${saved} saved` : ""}</div>
        <div class="row" style="margin-top:14px">
          ${total ? `<button class="pri" id="mresume">${MICON.play} ${started ? "Continue" : "Start"} · ${esc(next?.title || "")}</button>` : ""}
          <button id="mlib" class="${d.in_library ? "on2" : ""}">${d.in_library ? MICON.heartOn + " In library" : MICON.heart + " Add to library"}</button>
          <button class="icon" id="mref" title="Refresh from the site">${MICON.refresh}</button>
          <button class="icon" id="mtrk" title="Tracking (AniList, MyAnimeList)">${MICON.track}</button>
          ${d.url.startsWith("http") ? `<a href="${esc(d.url)}" target="_blank" title="Open the site"><button class="icon">${MICON.globe}</button></a>` : ""}
          <button class="icon" id="mmore" title="More">${MICON.more}</button>
        </div>
        ${d.in_library ? `<label class="toggle" style="margin:12px 0 0;font-size:13.5px"><input type="checkbox" class="sw" id="mfollow" ${d.follow ? "checked" : ""}> Download new chapters automatically</label>` : ""}
      </div></div>
    ${d.mihon_site ? `<div class="warn" style="margin:10px 0">${esc(d.warning)} <a href="#/manga/migrate/${id}" style="color:var(--ac)">Migrate now</a></div>` : ""}
    ${d.summary ? `<div class="mdesc" id="mdesc">${esc(d.summary)}</div>` : ""}
    ${genres.length ? `<div class="genres">${genres.map(g => `<span>${esc(g)}</span>`).join("")}</div>` : ""}
    <div class="mtool" style="margin-top:14px"><h2 style="margin:0">${total} chapter${total === 1 ? "" : "s"}</h2><span class="grow"></span>
      <button class="sm" id="mchf">${MICON.filter} Filter${nf ? " · " + nf : ""}</button>
      <button class="sm" id="mchs">${MICON.sort} ${esc(CHSORT.find(s => s[0] === mp("chsort", "source"))[1])} ${mp("chdir", -1) > 0 ? "↑" : "↓"}</button>
      ${isLocal ? "" : `<button class="sm" id="mchdl">${MICON.dl} Download</button>`}
      <button class="sm" id="mchsel">☑ Select</button></div>
    ${total ? `<div class="chs" id="mchs_list">${list.map(c => chRow(c, d)).join("") || `<div class="empty">No chapters match the filter</div>`}</div>`
      : `<div class="empty"><b>No chapters yet</b>${d.warning ? esc(d.warning) : "The site lists none for this title."}</div>`}`;
  if (keep) scrollTo(0, y);
  MG.drawnManga = id;
  const reload = async () => { const nd = await api(`/api/manga/m/${id}`).catch(() => null); if (nd && live(tok)) { MG.manga.set(id, nd); drawManga(tok, nd); } };
  if ($("#mresume")) $("#mresume").onclick = () => mOpenChapter(next.id, d);
  if ($("#mdesc")) $("#mdesc").onclick = () => $("#mdesc").classList.toggle("open");
  $("#mlib").onclick = async e => {
    if (d.in_library) {
      e.stopPropagation();
      popMenu($("#mlib"), [["🗂 Set categories…", async () => { await pickCats([id], d.cats); reload(); }], ["✕ Remove from library", async () => { await post(`/api/manga/m/${id}/library`, { in: false }); toast("Removed from your library"); reload(); }, true]]);
      return;
    }
    await post(`/api/manga/m/${id}/library`, { in: true });
    const cats = await api("/api/manga/cats");
    if (cats.length) await pickCats([id], []);
    toast("Added to your library"); reload();
  };
  if ($("#mfollow")) $("#mfollow").onchange = async e => { await post(`/api/manga/m/${id}/set`, { follow: e.target.checked }); toast(e.target.checked ? "New chapters will download by themselves" : "Off"); };
  $("#mtrk").onclick = () => trackDialog(id);
  $("#mref").onclick = async () => { const b = $("#mref"); b.innerHTML = `<span class="spin"></span>`; try { const r = await post(`/api/manga/m/${id}/refresh`); toast(r.new ? `${r.new} new chapter${r.new > 1 ? "s" : ""}` : `Up to date · ${r.total} chapters`); } catch (e) { toast(e.message, 6000); } reload(); };
  $("#mmore").onclick = e => { e.stopPropagation(); popMenu($("#mmore"), [
    ...(d.src !== "local" && d.src !== "link" ? [["⇄ Migrate to another source…", () => location.hash = "#/manga/migrate/" + id]] : []),
    ...(saved ? [["⤓ Export downloaded chapters as CBZ", () => exportItems({ source: id, format: "cbz" })], ["⤓ Export as PDF", () => exportItems({ source: id, format: "pdf" })]] : []),
    ["✓ Mark all read", async () => { await post("/api/manga/chapters", { ids: d.chapters.map(c => c.id), action: "read" }); reload(); }],
    ["↺ Mark all unread", async () => { await post("/api/manga/chapters", { ids: d.chapters.map(c => c.id), action: "unread" }); reload(); }],
    ...(d.url.startsWith("http") ? [["🔗 Copy link", () => navigator.clipboard?.writeText(d.url).then(() => toast("Copied"))]] : []),
    ...(saved && !isLocal ? [["🗑 Delete all downloads", async () => { if (!confirm(`Delete ${saved} downloaded chapters?`)) return; await post("/api/manga/chapters", { ids: d.chapters.filter(c => c.status === "done").map(c => c.id), action: "delete" }); reload(); }, true]] : []),
  ]); };
  $("#mchf").onclick = e => { e.stopPropagation(); const F = [["unread", "Unread"], ["downloaded", "Downloaded"], ["bookmark", "Bookmarked"]]; popMenu($("#mchf"), [...F.map(([k, l]) => [`${f[k] ? "☑" : "☐"} ${l}`, () => { f[k] = !f[k]; setMP("chfilt", f); drawManga(tok, d); }])]); };
  $("#mchs").onclick = e => { e.stopPropagation(); popMenu($("#mchs"), [...CHSORT.map(([k, l]) => [`${mp("chsort", "source") === k ? "● " : "○ "}${l}`, () => { setMP("chsort", k); drawManga(tok, d); }]), [mp("chdir", -1) > 0 ? "↓ Newest first" : "↑ Oldest first", () => { setMP("chdir", -mp("chdir", -1)); drawManga(tok, d); }]]); };
  if ($("#mchdl")) $("#mchdl").onclick = e => { e.stopPropagation(); const dl = async w => { const r = await post(`/api/manga/m/${id}/download`, { what: w }); toast(r.queued ? `Downloading ${r.queued} chapter${r.queued > 1 ? "s" : ""}` : "Nothing new to download"); reload(); };
    popMenu($("#mchdl"), [["Next chapter", () => dl("1")], ["Next 5", () => dl("5")], ["Next 10", () => dl("10")], ["Next 25", () => dl("25")], ["All unread", () => dl("unread")], ["Everything", () => dl("all")], ["Choose…", () => { MG.chSel = new Set(); drawManga(tok, d); drawChSel(tok, d); }]]); };
  $("#mchsel").onclick = () => { MG.chSel = MG.chSel ? null : new Set(); drawManga(tok, d); drawChSel(tok, d); };
  const l = $("#mchs_list");
  if (l) {
    l.addEventListener("click", e => {
      const b = e.target.closest("[data-dl]"); if (b) { e.stopPropagation(); chapterDlClick(+b.dataset.dl, b, reload); return; }
      const m = e.target.closest("[data-chm]"); if (m) { e.stopPropagation(); chMenu(+m.dataset.chm, m, d, reload); return; }
      const r = e.target.closest("[data-cid]"); if (!r || wasLong(r)) return;
      if (MG.chSel) { toggleChSel(+r.dataset.cid, e.shiftKey, tok, d); return; }
      mOpenChapter(+r.dataset.cid, d);
    });
    onLongPress(l, "[data-cid]", el => { if (!MG.chSel) MG.chSel = new Set(); toggleChSel(+el.dataset.cid, false, tok, d); });
  }
  if (MG.chSel) drawChSel(tok, d);
  const active = d.chapters.some(c => c.job && (c.job.status === "running" || c.job.status === "queued") || c.status === "queued" || c.status === "downloading");
  if (MG.poll) { clearInterval(MG.poll); MG.poll = null; }
  if (active) MG.poll = setInterval(() => { if (live(tok) && !document.hidden && !$(".menu")) reload(); }, 1500);
}

function chRow(c, d) {
  const sub = [c.date ? fmtDate(c.date) : "", c.scanlator, !c.read && c.position > 0 ? `page ${Math.floor(c.position / 1000) + 1}${c.duration ? ` of ${Math.round(c.duration / 1000)}` : ""}` : ""].filter(Boolean).join(" · ");
  return `<div class="ch ${c.read ? "read" : ""} ${MG.chSel?.has(c.id) ? "picked" : ""}" data-cid="${c.id}">
    ${MG.chSel ? `<input type="checkbox" ${MG.chSel.has(c.id) ? "checked" : ""} tabindex="-1">` : ""}
    <div class="ct"><b>${c.bookmark ? `<span class="bm">${MICON.bmon}</span>` : ""}${c.new && !c.read ? `<span class="nwd"></span>` : ""}${esc(c.title)}</b>${sub ? `<span>${esc(sub)}</span>` : ""}</div>
    ${dlButton(c)}<button class="dlb" data-chm="${c.id}" title="More">${MICON.more}</button></div>`;
}
function chMenu(cid, anchor, d, after) {
  const c = d.chapters.find(x => x.id === cid); if (!c) return;
  const act = a => post("/api/manga/chapters", { ids: [cid], action: a }).then(after);
  popMenu(anchor, [
    [c.bookmark ? "🔖 Remove bookmark" : "🔖 Bookmark", () => act(c.bookmark ? "unbookmark" : "bookmark")],
    [c.read ? "↺ Mark unread" : "✓ Mark read", () => act(c.read ? "unread" : "read")],
    ["⤒ Mark everything before as read", () => act("read_before")],
    ...(c.local ? [] : c.status === "done" ? [["🗑 Delete download", () => act("delete"), true]] : [["⬇ Download", () => act("download")]]),
    ...(c.url.startsWith("http") ? [["🌐 Open on the site", () => open(c.url, "_blank")]] : []),
  ]);
}
function toggleChSel(cid, range, tok, d) {
  if (range && MG.chLast != null) {
    const order = sortedChapters(d).map(c => c.id); const a = order.indexOf(MG.chLast), b = order.indexOf(cid);
    order.slice(Math.min(a, b), Math.max(a, b) + 1).forEach(x => MG.chSel.add(x));
  } else MG.chSel.has(cid) ? MG.chSel.delete(cid) : MG.chSel.add(cid);
  MG.chLast = cid;
  $$("#mchs_list [data-cid]").forEach(r => { const on = MG.chSel.has(+r.dataset.cid); r.classList.toggle("picked", on); const cb = $("input", r); if (cb) cb.checked = on; else if (MG.chSel) drawManga(tok, d); });
  drawChSel(tok, d);
}
function drawChSel(tok, d) {
  if (!MG.chSel) { selBar(null); return; }
  const ids = [...MG.chSel], n = ids.length, isLocal = d.src === "local";
  selBar(`<b>${n} selected</b><span class="mu" style="font-size:12px">Shift-click picks a range</span><span class="grow"></span>
    <button class="sm" data-a="all">Select all</button><button class="sm" data-a="read">✓ Read</button><button class="sm" data-a="unread">↺ Unread</button><button class="sm" data-a="bookmark">🔖 Bookmark</button>
    ${isLocal ? "" : `<button class="sm" data-a="download">⬇ Download</button><button class="sm" data-a="delete">🗑 Delete download</button>`}
    ${n === 1 ? `<button class="sm" data-a="read_before">⤒ Read up to here</button>` : ""}<button class="sm icon" data-a="close">${MICON.x}</button>`);
  $$("#mselbar [data-a]").forEach(b => b.onclick = async () => {
    const a = b.dataset.a;
    if (a === "close") { MG.chSel = null; selBar(null); drawManga(tok, d); return; }
    if (a === "all") { sortedChapters(d).forEach(c => MG.chSel.add(c.id)); drawManga(tok, d); drawChSel(tok, d); return; }
    if (!n) return;
    if (a === "bookmark") { const all = ids.every(i => d.chapters.find(c => c.id === i)?.bookmark); await post("/api/manga/chapters", { ids, action: all ? "unbookmark" : "bookmark" }); }
    else { const r = await post("/api/manga/chapters", { ids, action: a }); if (a === "download") toast(`Downloading ${r.done}`); if (a === "delete") toast(`Deleted ${r.done}`); }
    MG.chSel = null; selBar(null);
    const nd = await api(`/api/manga/m/${d.id}`); if (live(tok)) { MG.manga.set(d.id, nd); drawManga(tok, nd); }
  });
}

// ---------- migrate ----------
async function mMigrate(tok, id) {
  const m = await api(`/api/manga/m/${id}`); if (!live(tok)) return;
  const q = params().get("q") || m.title;
  const d = await loadSources(); if (!live(tok)) return;
  const list = d.sources.filter(s => s.enabled && s.has_search && s.id !== m.src && s.kind !== "local");
  view.innerHTML = `<div class="row" style="margin-bottom:6px"><a href="#/manga/m/${id}" class="mu">‹ ${esc(m.title)}</a></div><h1>Move to another source</h1>
    <div class="mu" style="margin:-10px 0 12px;font-size:13.5px">Pick the same manga on another source. What you've read, bookmarks, categories and settings come along (matched by chapter number).</div>
    <div class="addbar"><input id="mgq" class="grow" value="${esc(q)}"><button class="pri" id="mggo">${MICON.search} Search</button></div>
    <div id="mmgroot">${list.length ? list.map(s => `<div class="gs" data-gs="${esc(s.id)}"><h2>${esc(s.name)}</h2><div class="gstrip"><span class="spin"></span></div></div>`).join("") : `<div class="empty"><b>No other sources can search</b>Add another site in Browse first.</div>`}</div>`;
  const go = () => { const v = $("#mgq").value.trim(); if (v) location.hash = `#/manga/migrate/${id}?q=${encodeURIComponent(v)}`; };
  $("#mggo").onclick = go; $("#mgq").onkeydown = e => { if (e.key === "Enter") go(); };
  $("#mmgroot").addEventListener("click", async e => {
    const c = e.target.closest(".mc[data-url]"); if (!c) return;
    const src = c.closest("[data-gs]").dataset.gs, sname = list.find(s => s.id === src)?.name;
    const how = await mDialog(`Move to ${sname}?`, `<div style="display:flex;gap:12px"><div class="mc" style="width:90px;flex:none"><div class="ci">${coverBox($("img", c)?.src, c.dataset.mtitle)}</div></div><div><b>${esc(c.dataset.mtitle)}</b><div class="mu" style="font-size:13.5px;margin-top:6px">“Move” swaps the old entry for this one. “Copy” keeps both in your library.</div></div></div>`,
      [["Cancel", null], ["Copy", () => "copy"], ["Move", () => "move", true]]);
    if (how !== "copy" && how !== "move") return;
    toast("Moving… reading the new source", 8000);
    try { const r = await post("/api/manga/migrate", { from: id, src, url: c.dataset.url, title: c.dataset.mtitle, cover: c.dataset.cover, keep_old: how === "copy" }); toast(`Done — ${r.copied} read chapters carried over`); location.hash = "#/manga/m/" + r.id; }
    catch (x) { toast(x.message, 6000); }
  });
  for (const s of list) {
    if (!live(tok)) return;
    const box = $(`[data-gs="${CSS.escape(s.id)}"] .gstrip`);
    try { const r = await api(`/api/manga/src/${encodeURIComponent(s.id)}/browse?mode=search&q=${encodeURIComponent(q)}`); if (box) box.innerHTML = r.items.length ? r.items.slice(0, 20).map(resultCard).join("") : `<span class="mu">No results</span>`; }
    catch (e) { if (box) { box.innerHTML = `<span class="err" style="font-size:13px">${errHtml(e.message)}</span>`; wireChecks(box); } }
  }
}

// ======================= Sources & extensions =======================
async function mExt(tok) {
  const tab = params().get("tab") || "site";
  const d = await loadSources(true); if (!live(tok)) return;
  const T = [["site", "Add a site"], ["lists", "Source lists"], ["installed", "Installed"], ["paste", "Paste rules"]];
  view.innerHTML = `<div class="row" style="margin-bottom:6px"><a href="#/manga/browse" class="mu">‹ Browse</a></div><h1>Sources & extensions</h1>
    ${tabBar("#/manga/ext", tab, T)}<div id="mext"></div>`;
  const box = $("#mext");
  const pcNote = S.who.local ? "" : `<div class="warn">Adding sources is done on the PC (for safety). You can browse and read them here once they're added.</div>`;
  if (tab === "site") {
    box.innerHTML = `${pcNote}<div class="panel"><b>Paste a manga site's address</b><div class="mu" style="font-size:13.5px;margin:4px 0 12px">Lumen looks at how the site is built. Many manga sites share a few common layouts (Madara, MangaThemesia) — when it recognises one, the site becomes a source with Popular, Latest, Search, chapters and downloads.</div>
      <div class="row"><input id="msite" class="grow" placeholder="https://…" ${S.who.local ? "" : "disabled"}><button class="pri" id="msitego" ${S.who.local ? "" : "disabled"}>Check</button></div></div><div id="msiteres" style="margin-top:14px"></div>`;
    const check = async () => {
      const u = $("#msite").value.trim(); if (!u) return;
      const res = $("#msiteres"); res.innerHTML = `<div class="empty"><span class="spin"></span><br><br>Looking at the site…</div>`;
      try {
        const r = await post("/api/manga/sites/detect", { url: u });
        res.innerHTML = `<div class="panel"><div class="row"><b style="font-size:17px">✓ Recognised: ${esc(r.detected.layout)}</b>${r.exists ? `<span class="st">already added — this updates it</span>` : ""}</div>
          <div class="field" style="margin-top:12px"><label>Name</label><input id="msname" value="${esc(r.detected.name)}"></div>
          <label class="toggle"><input type="checkbox" id="ms18"> Adult (18+) site</label>
          ${r.sample.length ? `<div class="mu" style="font-size:13px;margin-bottom:6px">Found on its Popular list:</div><div class="gstrip">${r.sample.map(x => `<div class="mc"><div class="ci">${coverBox(x.cover, x.title)}</div><div class="cn">${esc(x.title)}</div></div>`).join("")}</div>`
            : `<div class="warn">The layout matches, but its list came back empty${r.error ? `: ${esc(r.error)}` : ""}. It may still work for search and pasted links.</div>`}
          <div class="row" style="margin-top:14px"><button class="pri" id="msadd">＋ Add source</button></div></div>`;
        $("#msadd").onclick = async () => { try { const a = await post("/api/manga/sites/add", { def: r.def, name: $("#msname").value, nsfw: $("#ms18").checked }); MG.sources = null; toast(`Added “${a.name}”`); location.hash = `#/manga/src/${encodeURIComponent(a.installed)}`; } catch (e) { toast(e.message, 6000); } };
      } catch (e) { res.innerHTML = `<div class="panel"><b>Not this time</b><div class="mu" style="margin-top:4px">${errHtml(e.message)}</div><div class="mu" style="font-size:13px;margin-top:8px">You can still paste links to manga pages from that site in Browse — Lumen will try to read them.</div></div>`; wireChecks(res); }
    };
    $("#msitego").onclick = check; $("#msite").onkeydown = e => { if (e.key === "Enter") check(); };
  } else if (tab === "lists") {
    box.innerHTML = `${pcNote}<div class="panel"><b>Add a source list</b><div class="mu" style="font-size:13.5px;margin:4px 0 12px">A link to a Lumen source list (or a single source) someone shares. Sources are rule files: they can't run code on your PC.</div>
      <div class="row"><input id="mrepo" class="grow" placeholder="https://…/index.json" ${S.who.local ? "" : "disabled"}><button class="pri" id="mrepogo" ${S.who.local ? "" : "disabled"}>Add</button></div></div><div id="mrepos"><div class="empty"><span class="spin"></span></div></div>`;
    $("#mrepogo").onclick = async () => { const u = $("#mrepo").value.trim(); if (!u) return; try { const r = await post("/api/manga/repos", { url: u }); toast(r.installed ? `Installed “${r.name}”` : `Added — ${r.count} sources`); MG.sources = null; route(); } catch (e) { toast(e.message, 6000); } };
    const r = await api("/api/manga/repos"); if (!live(tok)) return;
    $("#mrepos").innerHTML = `${r.repos.length ? `<h2>Your lists</h2><div class="list">${r.repos.map(x => `<div class="li"><div class="tt"><b>${esc(x.name || x.url)}</b><span>${esc(x.url)} · ${x.count} sources</span></div><button class="sm" data-rrm="${esc(x.url)}" style="color:var(--er)">Remove</button></div>`).join("")}</div>` : ""}
      ${r.available.length ? `<h2>Available</h2><div class="list">${r.available.map(s => `<div class="srcrow">${srcIcon(s)}<div class="sn"><b>${esc(s.name)} ${s.lang ? `<span class="lng">${esc(s.lang)}</span>` : ""} ${s.nsfw ? `<span class="n18">18+</span>` : ""}</b><span>${esc(s.about || "")} v${s.version}</span></div>
        ${s.update ? `<button class="sm pri" data-inst="${esc(s.id)}" data-repo="${esc(s.repo)}">Update</button>` : s.installed ? `<span class="st done">Installed</span>` : `<button class="sm pri" data-inst="${esc(s.id)}" data-repo="${esc(s.repo)}" ${S.who.local ? "" : "disabled"}>Install</button>`}</div>`).join("")}</div>`
        : `<div class="empty">No source lists yet.</div>`}`;
    $$("[data-rrm]").forEach(b => b.onclick = async () => { await api("/api/manga/repos", { method: "DELETE", body: { url: b.dataset.rrm } }); route(); });
    $$("[data-inst]").forEach(b => b.onclick = async () => { b.disabled = true; try { const x = await post("/api/manga/install", { repo: b.dataset.repo, id: b.dataset.inst }); toast(`Installed “${x.name}”`); MG.sources = null; route(); } catch (e) { toast(e.message, 6000); b.disabled = false; } });
  } else if (tab === "installed") {
    const list = d.sources.filter(s => s.kind !== "local");
    box.innerHTML = `<div class="list">${list.map(s => `<div class="srcrow" data-msrc="${esc(s.id)}">${srcIcon(s)}<div class="sn"><b>${esc(s.name)} ${s.nsfw ? `<span class="n18">18+</span>` : ""} ${s.enabled ? "" : `<span class="lng">off</span>`}</b>
      <span>${esc(s.base.replace(/^https?:\/\//, ""))}${s.custom_base ? " (changed)" : ""} · ${esc(s.origin === "builtin" ? "built in" : s.origin === "site" ? "added site" : s.origin === "pasted" ? "pasted rules" : "from " + s.origin)} · v${s.version}</span></div>
      <button class="sm icon" data-smore="${esc(s.id)}">${MICON.more}</button></div>`).join("")}</div>`;
    box.addEventListener("click", e => { const m = e.target.closest("[data-smore]"); if (m) { e.stopPropagation(); srcMenu(list.find(s => s.id === m.dataset.smore), m); return; } const r = e.target.closest("[data-msrc]"); if (r) location.hash = `#/manga/src/${encodeURIComponent(r.dataset.msrc)}`; });
  } else {
    box.innerHTML = `${pcNote}<div class="panel"><b>Paste a source's rules (JSON)</b><div class="mu" style="font-size:13.5px;margin:4px 0 10px">For sites Lumen doesn't recognise, a source is a short list of rules: where the site keeps its lists, chapters and pictures. Lumen checks the rules before installing.</div>
      <textarea id="mrules" rows="14" style="width:100%;background:var(--p2);border:0;border-radius:12px;padding:12px;font:13px/1.45 ui-monospace,Consolas,monospace;color:var(--tx)" placeholder='{ "lumen": 1, "name": "My site", "base": "https://…", "popular": {…}, "chapters": {…}, "pages": {…} }' ${S.who.local ? "" : "disabled"}></textarea>
      <div class="row" style="margin-top:10px"><button class="pri" id="mrulesgo" ${S.who.local ? "" : "disabled"}>Check & install</button><span class="mu" style="font-size:12.5px">Tip: “Save its rules” on any source gives you a working example to start from.</span></div></div>`;
    $("#mrulesgo").onclick = async () => { try { const r = await post("/api/manga/install", { text: $("#mrules").value }); MG.sources = null; toast(`Installed “${r.name}”`); location.hash = `#/manga/src/${encodeURIComponent(r.installed)}`; } catch (e) { toast(e.message, 7000); } };
  }
}

// ======================= Settings card =======================
function mangaSettingsCard(s) {
  const num = (id, title, sub, val, opts) => `<div class="setrow"><div class="lbl"><b>${title}</b>${sub ? `<span>${sub}</span>` : ""}</div><div class="seg" id="${id}">${opts.map(([v, l]) => `<button data-v="${v}" class="${+v === +val ? "on" : ""}">${l}</button>`).join("")}</div></div>`;
  return `<div class="card2" id="mangaset"><h3>Manga & comics</h3>
    ${num("s_mup", "Check for new chapters", "For manga in your library.", s.manga_update_hours, [[0, "Off"], [6, "6 h"], [12, "12 h"], [24, "Daily"], [168, "Weekly"]])}
    ${swRow("s_mauto", "Download new chapters", "As soon as they're found, for every manga in your library. You can also switch it on per manga.", s.manga_auto_dl)}
    ${num("s_mahead", "Download ahead while reading", "The next chapters get saved while you read.", s.manga_ahead, [[0, "Off"], [2, "2"], [3, "3"], [5, "5"], [10, "10"]])}
    ${swRow("s_mdel", "Delete chapters after reading", "Frees space. Bookmarked chapters are kept.", s.manga_delete_read)}
    ${swRow("s_mskip", "Skip finished manga when checking", "Completed and cancelled titles aren't checked.", s.manga_skip_completed)}
    ${swRow("s_m18", "Show 18+ sources", "", s.manga_nsfw)}
    <div class="setrow"><div class="lbl"><b>Import a Mihon or Tachiyomi backup</b><span>Your library, categories, read and bookmarked chapters, history and AniList/MyAnimeList links (.tachibk or .proto.gz).</span></div>
      <label class="btnlike"><input type="file" id="s_mbak" accept=".tachibk,.gz,.proto,application/gzip,application/octet-stream" hidden><span class="sm" style="display:inline-block;background:var(--p2);padding:6px 12px;border-radius:10px;cursor:pointer">Choose file…</span></label></div>
  </div>`;
}
async function mihonImport(file) {
  toast("Reading your backup…", 3000);
  try {
    const r = await fetch("/api/manga/import/mihon", { method: "POST", headers: { "Content-Type": "application/octet-stream" }, body: file });
    const d = await r.json(); if (!r.ok) throw new Error(d.error || "Import failed");
    const un = d.unmatched.length ? `<p><b>Sites Lumen doesn't have yet</b> — add them in Browse → Add a site, then open each manga and use Migrate:</p><ul>${d.unmatched.map(u => `<li>${esc(u.source)} · ${u.count} manga</li>`).join("")}</ul>` : "";
    await mDialog("Backup imported", `<p>${d.manga} manga in your library (${d.added} new) · ${d.read} chapters marked read · ${d.categories} categories${d.links ? ` · ${d.links} AniList/MyAnimeList links` : ""}.</p>${d.matched ? `<p>${d.matched} work right away with sources you have.</p>` : ""}${un}`, [["Open library", () => { location.hash = "#/manga"; }, true]]);
  } catch (e) { toast(e.message, 6000); }
}
function mangaSettingsWire() {
  if ($("#s_mbak")) $("#s_mbak").onchange = e => { const f = e.target.files[0]; if (f) mihonImport(f); e.target.value = ""; };
  const seg = (id, key) => $$(`#${id} button`).forEach(b => b.onclick = async () => { if (await saveSet({ [key]: +b.dataset.v })) $$(`#${id} button`).forEach(x => x.classList.toggle("on", x === b)); });
  seg("s_mup", "manga_update_hours"); seg("s_mahead", "manga_ahead");
  wireSw("s_mauto", "manga_auto_dl"); wireSw("s_mdel", "manga_delete_read"); wireSw("s_mskip", "manga_skip_completed"); wireSw("s_m18", "manga_nsfw");
  if (params().get("s") === "manga") setTimeout(() => $("#mangaset")?.scrollIntoView({ behavior: "smooth", block: "start" }), 50);
}
function mangaAdvanced(s) {
  return `<div class="card2"><h3>Manga downloads</h3>
    ${swRow("a_mcbz", "Save chapters as CBZ", "One file per chapter, with ComicInfo.xml (works in Mihon, Komga, Kavita…). Off saves folders of pictures.", s.manga_cbz)}
    <div class="setrow"><div class="lbl"><b>Local manga folder</b><span>The Local source reads this folder: one folder per manga, chapters inside as CBZ, ZIP, PDF or folders of pictures.</span></div></div>
    <div class="row" style="padding-bottom:14px"><input id="a_mlocal" class="grow" placeholder="(Local manga in your download folder)" value="${esc(s.manga_local_dir || "")}" ${S.who.local ? "" : "disabled"}>${S.who.local ? `<button id="a_mlocal_save">Save</button>` : ""}</div>
    <div class="setrow"><div class="lbl"><b>Cache for pages read online</b><span>Pages you read without downloading are kept so re-reading is instant.</span></div>
      <div class="seg" id="a_mcache">${[[200, "200 MB"], [400, "400 MB"], [1000, "1 GB"], [3000, "3 GB"]].map(([v, l]) => `<button data-v="${v}" class="${+v === +s.manga_cache_mb ? "on" : ""}">${l}</button>`).join("")}</div></div>
  </div><div class="card2"><h3>Sources</h3><div class="setrow"><div class="lbl"><b>Sources & extensions</b><span>Add sites, source lists, or paste rules for a site Lumen doesn't know.</span></div><a href="#/manga/ext"><button>Open</button></a></div></div>`;
}
function mangaAdvancedWire() {
  wireSw("a_mcbz", "manga_cbz");
  if ($("#a_mlocal_save")) $("#a_mlocal_save").onclick = () => saveSet({ manga_local_dir: $("#a_mlocal").value.trim() });
  $$("#a_mcache button").forEach(b => b.onclick = async () => { if (await saveSet({ manga_cache_mb: +b.dataset.v })) $$("#a_mcache button").forEach(x => x.classList.toggle("on", x === b)); });
}

// ======================= The manga reader =======================
// Modes like Mihon: paged left→right, paged right→left, paged vertical, webtoon (long strip),
// continuous vertical (strip with gaps). Spreads, split wide pages, crop borders, tap zones, zoom.
const MR = { on: false, id: 0, data: null, pages: [], i: 0, trans: null, mode: "rtl", mid: 0, chain: [], dims: new Map(), proc: new Map(), zoom: { s: 1, x: 0, y: 0 }, saveT: 0, lock: null, chapters: null, spreadStart: [] };
const MRP = () => JSON.parse(localStorage.getItem("lumen.mreader") || "{}");
const mrp = (k, d) => MRP()[k] ?? d;
function setMRP(k, v) { const p = MRP(); p[k] = v; localStorage.setItem("lumen.mreader", JSON.stringify(p)); }
const MODES = [["rtl", "Right to left"], ["ltr", "Left to right"], ["vertical", "Vertical pages"], ["webtoon", "Long strip"], ["continuous", "Long strip with gaps"]];
const paged = () => ["rtl", "ltr", "vertical"].includes(MR.mode);
const strip = () => !paged();

async function mOpenChapter(cid, mangaData) {
  let data;
  try { data = await api(`/api/manga/chapter/${cid}/pages`); }
  catch (e) {
    if (/Download this chapter first/.test(e.message)) { await readWhenReady(cid); return; }
    toast(e.message, 6000); return;
  }
  if (data.type === "pdf") { openReader(cid); return; }
  if (!data.pages.length) { toast("This chapter has no pages"); return; }
  const firstOpen = !MR.on;
  if (firstOpen) { history.pushState({ lumenReader: true }, ""); closeMenu(); try { ma.pause(); } catch {} }
  MR.on = true; MR.id = cid; MR.data = data; MR.pages = data.pages; MR.mid = data.manga?.id || 0; MR.trans = null; MR.proc.forEach(u => u.startsWith("blob:") && URL.revokeObjectURL(u)); MR.proc.clear(); MR.dims.clear(); MR.spreadStart = [];
  if (mangaData) MR.chapters = mangaData.chapters; else if (firstOpen || !MR.chapters) MR.chapters = null;
  MR.zoom = { s: 1, x: 0, y: 0 };
  // reading mode: this manga's own choice → the source's suggestion → your default → auto-detect
  let mode = null;
  const md = mangaData || MG.manga.get(MR.mid);
  if (md?.reader?.mode) mode = md.reader.mode;
  else if (MR.mid) { const m = await api(`/api/manga/m/${MR.mid}`).catch(() => null); if (m) { MG.manga.set(MR.mid, m); MR.chapters = MR.chapters || m.chapters; mode = m.reader?.mode || m.src_reading || null; } }
  MR.mode = mode || mrp("defmode", "auto");
  if (MR.mode === "auto") MR.mode = await detectMode();
  R.it = null;
  const it = data.item;
  const pos = it.watched ? 0 : (it.position || 0);
  MR.i = Math.min(MR.pages.length - 1, Math.floor(pos / 1000));
  MR.chain = [{ id: cid, data, title: it.title }];
  $("#reader").classList.remove("hidden", "chrome-off"); $("#rpanel").classList.add("hidden");
  $("#reader").classList.add("manga");
  applyMTheme();
  $("#rtocb").style.display = ""; $("#rtocb").innerHTML = `${MICON.list} Chapters`;
  $("#rbmb").style.display = ""; $("#rfsb").style.display = "";
  mrTitle();
  post(`/api/manga/chapter/${cid}/opened`).then(r => { if (r.queued) toast(r.queued > 1 ? `Downloading the next ${r.queued} chapters in the background` : "Downloading the next chapter in the background", 2600); }).catch(() => {});
  keepAwake(true);
  mrRender(pos % 1000 / 999);
}
async function detectMode() {
  // tall strips → long strip; otherwise right-to-left pages, like Mihon
  try { const d = await mrDims(Math.min(1, MR.pages.length - 1)); return d.h / d.w > 1.9 ? "webtoon" : "rtl"; } catch { return "rtl"; }
}
function mrTitle() {
  const cur = MR.chain[MR.ci || 0] || MR.chain[0];
  $("#rtitle").innerHTML = `${esc(MR.data.manga?.title || "")}<span class="mu" style="font-weight:400"> · ${esc(cur.title)}</span>`;
  const it = MR.chapters?.find(c => c.id === cur.id);
  $("#rbmb").innerHTML = it?.bookmark ? MICON.bmon : MICON.bm;
  $("#rbmb").title = it?.bookmark ? "Remove bookmark" : "Bookmark this chapter";
}
function applyMTheme() {
  const bg = { black: "#000", gray: "#2b2b2f", white: "#fff", dark: "#121318" }[mrp("bg", "black")] || "#000";
  const el = $("#reader"); el.style.setProperty("--rbg", bg); el.style.setProperty("--rtx", mrp("bg", "black") === "white" ? "#1d1d1f" : "#e6e2d9"); el.style.setProperty("--rbar", "rgba(14,15,19,.96)");
}
function mrHide(reroute = true) {
  if (!MR.on) return;
  mrSave(true);
  MR.on = false; keepAwake(false);
  $("#reader").classList.add("hidden"); $("#reader").classList.remove("manga"); $("#rbody").innerHTML = ""; $("#rbmb").style.display = "none"; $("#rfsb").style.display = "none";
  $("#rtocb").innerHTML = "☰ Contents"; $("#rslider").removeAttribute("dir");
  if (document.fullscreenElement) document.exitFullscreen().catch(() => {});
  MG.manga.delete(MR.mid); S.cache.clear(); if (reroute) setTimeout(route, 0);
}
async function keepAwake(on) {
  try { if (window.LumenAndroid) LumenAndroid.keepScreenOn(!!on && mrp("awake", true)); } catch {}
  try {
    if (on && mrp("awake", true) && "wakeLock" in navigator) { MR.lock = await navigator.wakeLock.request("screen"); }
    else if (!on && MR.lock) { MR.lock.release(); MR.lock = null; }
  } catch {}
}
document.addEventListener("visibilitychange", () => { if (MR.on && !document.hidden) keepAwake(true); });

function mrDims(i) {
  if (MR.dims.has(i)) return MR.dims.get(i);
  const p = new Promise((res, rej) => { const im = new Image(); im.onload = () => res({ w: im.naturalWidth, h: im.naturalHeight, img: im }); im.onerror = rej; im.src = MR.pages[i]; });
  MR.dims.set(i, p); p.catch(() => MR.dims.delete(i));
  return p;
}
// Crop borders / split wide pages: done with a canvas (pages come from Lumen, so that's allowed).
async function mrPicture(i, half) {
  const crop = mrp("crop", false);
  if (!crop && half == null) return MR.pages[i];
  const key = `${i}|${half}|${crop}`;
  if (MR.proc.has(key)) return MR.proc.get(key);
  let url = MR.pages[i];
  try {
    const { img, w, h } = await mrDims(i);
    let sx = 0, sy = 0, sw = w, sh = h;
    if (crop) {
      const k = Math.min(1, 240 / Math.max(w, h)), cw = Math.max(1, Math.round(w * k)), ch = Math.max(1, Math.round(h * k));
      const c = document.createElement("canvas"); c.width = cw; c.height = ch; const g = c.getContext("2d", { willReadFrequently: true }); g.drawImage(img, 0, 0, cw, ch);
      const px = g.getImageData(0, 0, cw, ch).data, at = (x, y) => { const o = (y * cw + x) * 4; return [px[o], px[o + 1], px[o + 2]]; };
      const corners = [at(0, 0), at(cw - 1, 0), at(0, ch - 1), at(cw - 1, ch - 1)];
      const bg = corners[0], same = (a, b) => Math.abs(a[0] - b[0]) + Math.abs(a[1] - b[1]) + Math.abs(a[2] - b[2]) < 60;
      if (corners.every(c2 => same(c2, bg))) {
        const rowEmpty = y => { for (let x = 0; x < cw; x++) if (!same(at(x, y), bg)) return false; return true; };
        const colEmpty = x => { for (let y = 0; y < ch; y++) if (!same(at(x, y), bg)) return false; return true; };
        let t = 0, b = ch - 1, l = 0, r = cw - 1;
        while (t < b && rowEmpty(t)) t++; while (b > t && rowEmpty(b)) b--; while (l < r && colEmpty(l)) l++; while (r > l && colEmpty(r)) r--;
        const pad = 2;
        t = Math.max(0, t - pad); l = Math.max(0, l - pad); b = Math.min(ch - 1, b + pad); r = Math.min(cw - 1, r + pad);
        if ((r - l + 1) * (b - t + 1) > cw * ch * 0.45) { sx = l / k; sy = t / k; sw = (r - l + 1) / k; sh = (b - t + 1) / k; }
      }
    }
    if (half != null) { sw = sw / 2; if (half === 1) sx += sw; }
    if (sx === 0 && sy === 0 && sw === w && sh === h) { MR.proc.set(key, url); return url; }
    const c = document.createElement("canvas"); c.width = Math.round(sw); c.height = Math.round(sh);
    c.getContext("2d").drawImage(img, sx, sy, sw, sh, 0, 0, c.width, c.height);
    const blob = await new Promise(r => c.toBlob(r, "image/jpeg", 0.92));
    url = URL.createObjectURL(blob);
  } catch {}
  MR.proc.set(key, url);
  return url;
}

function mrRender(frac = 0) {
  const body = $("#rbody");
  $("#rslider").max = Math.max(0, MR.pages.length - 1);
  if (MR.mode === "rtl") $("#rslider").setAttribute("dir", "rtl"); else $("#rslider").removeAttribute("dir");
  body.innerHTML = "";
  if (strip()) return mrStrip(frac);
  body.innerHTML = `<div class="mview" id="mview"><div class="mpage" id="mpage"></div></div>${mrp("pnum", true) ? `<div class="mpnum" id="mpnum"></div>` : ""}`;
  mrWirePaged();
  mrShow();
}

// ---------- paged ----------
function wideScreen() { return innerWidth >= innerHeight * 1.15 && innerWidth > 800; }
async function mrSpread(i) {
  // which pages show together, starting at i (spreads on wide screens; covers and wide pages alone)
  if (mrp("double", "auto") !== "auto" || !wideScreen() || MR.mode === "vertical") return [i];
  if (i === 0 || i >= MR.pages.length - 1) return [i];
  try { const [a, b] = await Promise.all([mrDims(i), mrDims(i + 1)]); if (a.w < a.h && b.w < b.h) return [i, i + 1]; } catch {}
  return [i];
}
async function mrShow() {
  const box = $("#mpage"); if (!box) return;
  MR.zoom = { s: 1, x: 0, y: 0 }; box.style.transform = "";
  const scale = mrp("scale", "screen");
  box.className = `mpage fit-${scale}`;
  if (MR.trans) { box.innerHTML = transCard(MR.trans); wireTrans(); mrBar(); return; }
  const i = MR.i;
  const spread = await mrSpread(i);
  if (MR.i !== i || !MR.on) return;
  MR.shown = spread;
  let urls;
  if (spread.length === 1 && mrp("split", false) && MR.mode !== "vertical" && !wideScreen()) {
    const d = await mrDims(i).catch(() => null);
    if (d && d.w > d.h * 1.15) {
      MR.half = MR.half ?? 0;
      const half = MR.mode === "rtl" ? 1 - MR.half : MR.half;
      urls = [await mrPicture(i, half)];
    } else { MR.half = null; urls = [await mrPicture(i)]; }
  } else { MR.half = null; urls = await Promise.all(spread.map(k => mrPicture(k))); }
  if (MR.i !== i || !MR.on) return;
  if (MR.mode === "rtl") urls = urls.slice().reverse();
  box.classList.toggle("dbl", urls.length > 1);
  box.innerHTML = urls.map(u => `<img src="${esc(u)}" alt="" draggable="false">`).join("");
  if (scale === "width" || scale === "original") box.scrollTop = 0;
  const last = spread.at(-1);
  for (let k = 1; k <= 4; k++) if (last + k < MR.pages.length) mrDims(last + k).catch(() => {});
  if (last >= MR.pages.length - 1) mrSave(true, true); else mrSave();
  mrBar();
}
function transCard(dir) {
  const cur = MR.data.item, nb = dir === "next" ? MR.data.next : MR.data.prev;
  const where = nb ? (nb.status === "done" ? "Downloaded" : "Online") : "";
  return `<div class="mtrans"><div>
    <div class="mu" style="font-size:13px;text-transform:uppercase;letter-spacing:.6px">${dir === "next" ? "Finished" : "Current"}</div><div style="font-size:18px;font-weight:650;margin:2px 0 18px">${esc(cur.title)}</div>
    ${nb ? `<div class="mu" style="font-size:13px;text-transform:uppercase;letter-spacing:.6px">${dir === "next" ? "Next" : "Previous"}</div><div style="font-size:18px;font-weight:650;margin:2px 0 4px">${esc(nb.title)}</div><div class="mu" style="font-size:12.5px;margin-bottom:18px">${where}</div>
      <button class="pri" id="mtgo">${dir === "next" ? "Next chapter ›" : "‹ Previous chapter"}</button>`
      : `<div style="font-size:16px;margin-bottom:18px">${dir === "next" ? "You're all caught up 🎉" : "This is the first chapter."}</div>`}
    <div style="margin-top:12px"><button class="sm" id="mtback">${dir === "next" ? "‹ Back to the last page" : "Back to the first page ›"}</button></div></div></div>`;
}
function wireTrans() {
  const go = $("#mtgo"), back = $("#mtback");
  if (go) go.onclick = e => { e.stopPropagation(); mrNeighbour(MR.trans); };
  if (back) back.onclick = e => { e.stopPropagation(); MR.trans = null; mrShow(); };
}
function mrNeighbour(dir) {
  const nb = dir === "next" ? MR.data.next : MR.data.prev; if (!nb) { toast(dir === "next" ? "That's the latest chapter" : "That's the first chapter"); return; }
  mrSave(true);
  mOpenChapter(nb.id).then(() => { if (dir === "prev" && paged()) { MR.i = MR.pages.length - 1; mrShow(); } });
}
async function mrTurn(step) {
  if (!MR.on) return;
  if (MR.trans) {
    if ((MR.trans === "next" && step > 0) || (MR.trans === "prev" && step < 0)) { mrNeighbour(MR.trans); return; }
    MR.trans = null; mrShow(); return;
  }
  // split wide page: two stops on the same page
  if (MR.half != null) {
    if (step > 0 && MR.half === 0) { MR.half = 1; mrShow(); return; }
    if (step < 0 && MR.half === 1) { MR.half = 0; mrShow(); return; }
  }
  const shown = MR.shown || [MR.i];
  if (step > 0) {
    const n = shown.at(-1) + 1;
    if (n >= MR.pages.length) { MR.trans = "next"; mrSave(true, true); mrShow(); return; }
    MR.spreadStart.push(MR.i); MR.i = n; MR.half = null;
  } else {
    if (MR.i <= 0) { MR.trans = "prev"; mrShow(); return; }
    let p = MR.spreadStart.length ? MR.spreadStart.pop() : MR.i - 1;
    if (p >= MR.i) p = MR.i - 1;
    MR.i = p; MR.half = step < 0 && mrp("split", false) ? 1 : null;
  }
  mrShow();
}
function mrGo(i) { MR.trans = null; MR.spreadStart = []; MR.half = null; MR.i = Math.max(0, Math.min(MR.pages.length - 1, i)); if (strip()) mrStripJump(MR.i, 0); else mrShow(); }

// Tap zones: what a tap at (x, y) does — "prev" | "next" | "menu".
function tapAction(x, y) {
  const z = mrp("tap", "lshape"), vert = MR.mode === "vertical" || strip();
  let a = "menu";
  if (z === "off") a = "menu";
  else if (z === "lshape") {
    if (x < 1 / 3) a = vert ? "prev" : "prev"; else if (x > 2 / 3) a = "next";
    else if (y < 1 / 3) a = "prev"; else if (y > 2 / 3) a = "next";
    if (vert && x < 1 / 3 && y > 2 / 3) a = "next";
  }
  else if (z === "kindle") { if (y < 0.2 && x > 0.25 && x < 0.75) a = "menu"; else a = x < 1 / 3 ? "prev" : "next"; }
  else if (z === "edge") { if (x < 0.2 || x > 0.8) a = "next"; else if (y > 0.8) a = "prev"; }
  else if (z === "lr") { a = x < 0.4 ? "prev" : x > 0.6 ? "next" : "menu"; }
  if (a !== "menu" && MR.mode === "rtl" && z !== "edge" && !(z === "lshape" && x >= 1 / 3 && x <= 2 / 3)) a = a === "next" ? "prev" : "next";
  if (a !== "menu" && mrp("invert", false)) a = a === "next" ? "prev" : "next";
  return a;
}
function mrWirePaged() {
  const v = $("#mview");
  let down = null, pts = new Map(), pinch = null, last = 0;
  v.addEventListener("pointerdown", e => { pts.set(e.pointerId, e); if (pts.size === 2) { const [a, b] = [...pts.values()]; pinch = { d: Math.hypot(a.clientX - b.clientX, a.clientY - b.clientY), s: MR.zoom.s }; down = null; } else down = { x: e.clientX, y: e.clientY, t: Date.now(), zx: MR.zoom.x, zy: MR.zoom.y }; v.setPointerCapture?.(e.pointerId); });
  v.addEventListener("pointermove", e => {
    if (!pts.has(e.pointerId)) return; pts.set(e.pointerId, e);
    if (pinch && pts.size === 2) { const [a, b] = [...pts.values()]; MR.zoom.s = Math.max(1, Math.min(5, pinch.s * Math.hypot(a.clientX - b.clientX, a.clientY - b.clientY) / pinch.d)); mrZoomApply(); return; }
    if (down && MR.zoom.s > 1) { MR.zoom.x = down.zx + (e.clientX - down.x); MR.zoom.y = down.zy + (e.clientY - down.y); mrZoomApply(); }
  });
  const up = e => {
    pts.delete(e.pointerId);
    if (pinch) { if (pts.size < 2) { pinch = null; if (MR.zoom.s < 1.05) { MR.zoom = { s: 1, x: 0, y: 0 }; mrZoomApply(); } } return; }
    if (!down) return;
    const dx = e.clientX - down.x, dy = e.clientY - down.y, dt = Date.now() - down.t; const d0 = down; down = null;
    if (e.target.closest("button")) return;
    if (MR.zoom.s > 1) { if (Math.hypot(dx, dy) < 6 && Date.now() - last < 300) { MR.zoom = { s: 1, x: 0, y: 0 }; mrZoomApply(); } last = Date.now(); return; }
    // swipe
    const horiz = MR.mode !== "vertical";
    if (dt < 600 && (horiz ? Math.abs(dx) > 50 && Math.abs(dx) > Math.abs(dy) : Math.abs(dy) > 50 && Math.abs(dy) > Math.abs(dx))) {
      const fwd = horiz ? (MR.mode === "rtl" ? dx > 0 : dx < 0) : dy < 0;
      mrTurn(fwd ? 1 : -1); return;
    }
    if (Math.hypot(dx, dy) > 8) return;
    // double tap / double click zooms in
    if (Date.now() - last < 280) { clearTimeout(MR.tapT); const r = v.getBoundingClientRect(); MR.zoom = { s: 2.2, x: (r.width / 2 - (d0.x - r.left)) * 1.2, y: (r.height / 2 - (d0.y - r.top)) * 1.2 }; mrZoomApply(); last = 0; return; }
    last = Date.now();
    const r = v.getBoundingClientRect(), a = tapAction((e.clientX - r.left) / r.width, (e.clientY - r.top) / r.height);
    clearTimeout(MR.tapT);
    MR.tapT = setTimeout(() => { if (a === "menu") $("#reader").classList.toggle("chrome-off"); else mrTurn(a === "next" ? 1 : -1); }, a === "menu" ? 220 : 0);
  };
  v.addEventListener("pointerup", up); v.addEventListener("pointercancel", e => { pts.delete(e.pointerId); down = null; pinch = null; });
  v.addEventListener("wheel", e => {
    if (e.ctrlKey) { e.preventDefault(); MR.zoom.s = Math.max(1, Math.min(5, MR.zoom.s * (e.deltaY < 0 ? 1.12 : 0.89))); if (MR.zoom.s === 1) MR.zoom.x = MR.zoom.y = 0; mrZoomApply(); return; }
    const pg = $("#mpage"), canScroll = pg && pg.scrollHeight > pg.clientHeight + 2;
    if (canScroll) { const atEnd = e.deltaY > 0 ? pg.scrollTop + pg.clientHeight >= pg.scrollHeight - 2 : pg.scrollTop <= 0; if (!atEnd) return; }
    e.preventDefault();
    if (Date.now() - (MR.wheelT || 0) < 350) return; MR.wheelT = Date.now();
    mrTurn(e.deltaY > 0 ? 1 : -1);
  }, { passive: false });
  v.addEventListener("contextmenu", e => { e.preventDefault(); pageMenu(e); });
}
function mrZoomApply() { const p = $("#mpage"); if (p) p.style.transform = MR.zoom.s > 1 ? `translate(${MR.zoom.x}px,${MR.zoom.y}px) scale(${MR.zoom.s})` : ""; }
function pageMenu(e) {
  const i = MR.i, url = MR.pages[i];
  const anchor = { getBoundingClientRect: () => ({ left: e.clientX, right: e.clientX, top: e.clientY, bottom: e.clientY }) };
  popMenu(anchor, [["⤓ Save this page", () => { const a = document.createElement("a"); a.href = url; a.download = `${(MR.data.manga?.title || "page").replace(/[\\/:*?"<>|]/g, "")} - ${MR.data.item.title} - ${i + 1}`; document.body.append(a); a.click(); a.remove(); }],
    ["🔗 Copy picture", async () => { try { const b = await (await fetch(url)).blob(); await navigator.clipboard.write([new ClipboardItem({ [b.type]: b })]); toast("Copied"); } catch { toast("Your browser can't copy pictures"); } }]]);
}

// ---------- long strip (webtoon) ----------
function mrStrip(frac) {
  const pad = mrp("pad", 0);
  $("#rbody").innerHTML = `<div class="mview scroll" id="mview"><div class="mstrip ${MR.mode === "continuous" ? "gaps" : ""}" id="mstrip" style="padding:0 ${pad}%"></div></div>${mrp("pnum", true) ? `<div class="mpnum" id="mpnum"></div>` : ""}`;
  MR.ci = 0;
  const s = $("#mstrip");
  s.innerHTML = MR.chain.map((c, k) => stripSection(c, k)).join("");
  const v = $("#mview");
  requestAnimationFrame(() => mrStripJump(MR.i, frac));
  let ticking = false;
  v.addEventListener("scroll", () => { if (!ticking) { ticking = true; requestAnimationFrame(() => { ticking = false; mrStripScroll(); }); } }, { passive: true });
  let down = null;
  v.addEventListener("pointerdown", e => { down = { x: e.clientX, y: e.clientY, t: Date.now() }; });
  v.addEventListener("pointerup", e => {
    if (!down || e.target.closest("button")) { down = null; return; }
    const moved = Math.hypot(e.clientX - down.x, e.clientY - down.y); down = null; if (moved > 8) return;
    const r = v.getBoundingClientRect(), a = tapAction((e.clientX - r.left) / r.width, (e.clientY - r.top) / r.height);
    if (a === "menu") $("#reader").classList.toggle("chrome-off"); else v.scrollBy({ top: (a === "next" ? 1 : -1) * v.clientHeight * 0.85, behavior: "smooth" });
  });
  v.addEventListener("contextmenu", e => { e.preventDefault(); pageMenu(e); });
  s.addEventListener("click", e => { const b = e.target.closest("[data-snext]"); if (b) { e.stopPropagation(); mrAppendNext(true); } const p = e.target.closest("[data-sprev]"); if (p) { e.stopPropagation(); mrNeighbour("prev"); } });
}
function stripSection(c, k) {
  const nb = c.data.next;
  return `<section data-k="${k}" data-cid="${c.id}">${k === 0 && c.data.prev ? `<div class="mtrans small"><button class="sm" data-sprev>‹ Previous: ${esc(c.data.prev.title)}</button></div>` : ""}
    ${c.data.pages.map((u, i) => `<img data-i="${i}" src="${esc(u)}" loading="${i < 4 ? "eager" : "lazy"}" alt="" draggable="false" onload="this.classList.add('ld')">`).join("")}
    <div class="mtrans strip" data-end="${k}"><div><div class="mu" style="font-size:13px">Finished</div><b>${esc(c.title)}</b>${nb ? `<div class="mu" style="font-size:13px;margin-top:14px">Next</div><b>${esc(nb.title)}</b><div style="margin-top:12px"><button class="pri sm" data-snext>Continue ›</button></div>` : `<div style="margin-top:12px">You're all caught up 🎉</div>`}</div></div></section>`;
}
function mrStripJump(i, frac) {
  const v = $("#mview"), sec = $(`#mstrip section[data-k="${MR.ci || 0}"]`); if (!v || !sec) return;
  const imgs = $$("img", sec);
  imgs.forEach((im, k) => { if (k <= i + 2) im.loading = "eager"; });
  let tries = 0;
  const t = setInterval(() => { const el = imgs[i]; if (el) v.scrollTop = el.offsetTop + (frac || 0) * el.offsetHeight; if (++tries > 10 || !MR.on) clearInterval(t); }, 120);
}
function mrStripScroll() {
  const v = $("#mview"); if (!v || !MR.on) return;
  const y = v.scrollTop + 1;
  const secs = $$("#mstrip section");
  let sec = secs[0];
  for (const s of secs) { if (s.offsetTop <= y) sec = s; else break; }
  if (!sec) return;
  const k = +sec.dataset.k;
  if (k !== (MR.ci || 0)) {
    // moved into another chapter: the one before is finished
    const prev = MR.chain[MR.ci || 0];
    if (k > (MR.ci || 0) && prev) markRead(prev.id);
    MR.ci = k; const c = MR.chain[k]; MR.id = c.id; MR.data = c.data; MR.pages = c.data.pages; $("#rslider").max = Math.max(0, MR.pages.length - 1); mrTitle();
    post(`/api/manga/chapter/${c.id}/opened`).catch(() => {});
  }
  const imgs = $$("img", sec);
  let i = 0;
  for (let n = 0; n < imgs.length; n++) { if (imgs[n].offsetTop <= y) i = n; else break; }
  MR.i = i;
  const el = imgs[i]; MR.frac = el ? Math.min(1, Math.max(0, (y - el.offsetTop) / Math.max(1, el.offsetHeight))) : 0;
  const end = $(`[data-end="${k}"]`, sec);
  const atEnd = end && end.offsetTop < v.scrollTop + v.clientHeight;
  if (atEnd) mrSave(true, true); else mrSave();
  mrBar();
  // nearly at the bottom: bring the next chapter in below
  const lastK = MR.chain.length - 1;
  if (k === lastK && v.scrollTop + v.clientHeight * 2.5 > v.scrollHeight && mrp("autonext", true)) mrAppendNext(false);
}
async function mrAppendNext(scroll) {
  const last = MR.chain.at(-1); const nb = last.data.next;
  if (!nb || MR.appending) return;
  if (MR.chain.length >= 6 && !scroll) return;
  MR.appending = true;
  try {
    const data = await api(`/api/manga/chapter/${nb.id}/pages`);
    if (!MR.on || data.type !== "images") return;
    MR.chain.push({ id: nb.id, data, title: data.item.title });
    const k = MR.chain.length - 1;
    $("#mstrip").insertAdjacentHTML("beforeend", stripSection(MR.chain[k], k));
    $(`[data-end="${k - 1}"] [data-snext]`)?.remove();
    if (scroll) { const sec = $(`#mstrip section[data-k="${k}"]`); if (sec) $("#mview").scrollTo({ top: sec.offsetTop, behavior: "smooth" }); }
  } catch (e) {
    if (/Download this chapter first/.test(e.message)) { toast(`Downloading “${nb.title}”…`); post("/api/manga/chapters", { ids: [nb.id], action: "download" }); }
    else if (scroll) toast(e.message, 5000);
  } finally { MR.appending = false; }
}

// ---------- progress ----------
const readMarked = new Set();
function markRead(id) {
  if (readMarked.has(id)) return; readMarked.add(id);
  const c = MR.chain.find(x => x.id === id), n = c?.data.pages.length || 1;
  fetch(`/api/items/${id}/progress`, { method: "POST", headers: { "Content-Type": "application/json" }, body: JSON.stringify({ position: (n - 1) * 1000 + 999, duration: n * 1000, watched: true }) }).catch(() => {});
  const ch = MR.chapters?.find(x => x.id === id); if (ch) ch.read = true;
}
function mrSave(force, done) {
  if (!MR.on) return;
  const now = Date.now(); if (!force && now - MR.saveT < 2500) return; MR.saveT = now;
  if (done) { markRead(MR.id); return; }
  const frac = strip() ? (MR.frac || 0) : 0;
  const position = MR.i * 1000 + Math.round(frac * 999), duration = MR.pages.length * 1000;
  const body = JSON.stringify({ position, duration });
  if (force && navigator.sendBeacon) navigator.sendBeacon(`/api/items/${MR.id}/progress`, new Blob([body], { type: "application/json" }));
  else fetch(`/api/items/${MR.id}/progress`, { method: "POST", headers: { "Content-Type": "application/json" }, body }).catch(() => {});
}
function mrBar() {
  const n = MR.pages.length, i = MR.trans === "next" ? n - 1 : MR.trans === "prev" ? 0 : MR.i;
  $("#rslider").value = i;
  const shown = MR.shown && paged() && !MR.trans ? MR.shown : [i];
  const label = shown.length > 1 ? `${shown[0] + 1}–${shown.at(-1) + 1} / ${n}` : `${i + 1} / ${n}`;
  $("#rpct").textContent = label;
  const pn = $("#mpnum"); if (pn) pn.textContent = MR.trans ? "" : label;
  $("#rprev").disabled = !MR.data.prev; $("#rnext").disabled = !MR.data.next;
  $("#rprev").textContent = "‹ Chapter"; $("#rnext").textContent = "Chapter ›";
}

// ---------- controls ----------
function mrKey(e) {
  const k = e.key;
  if (k === "Escape") { if (!$("#rpanel").classList.contains("hidden")) $("#rpanel").classList.add("hidden"); else closeReader(); return; }
  if (k === "f") { mrFullscreen(); return; }
  if (k === "n" || k === "]") { mrNeighbour("next"); return; }
  if (k === "p" || k === "[") { mrNeighbour("prev"); return; }
  if (k === "m") { $("#reader").classList.toggle("chrome-off"); return; }
  if (strip()) {
    const v = $("#mview"); if (!v) return;
    const step = { ArrowDown: 0.35, ArrowUp: -0.35, PageDown: 0.85, PageUp: -0.85, " ": e.shiftKey ? -0.85 : 0.85 }[k];
    if (step) { e.preventDefault(); v.scrollBy({ top: step * v.clientHeight, behavior: "smooth" }); }
    if (k === "Home") v.scrollTop = 0; if (k === "End") v.scrollTop = v.scrollHeight;
    return;
  }
  const rtl = MR.mode === "rtl";
  let step = 0;
  if (k === "ArrowRight") step = rtl ? -1 : 1; else if (k === "ArrowLeft") step = rtl ? 1 : -1;
  else if (k === "ArrowDown" || k === "PageDown" || (k === " " && !e.shiftKey)) step = 1;
  else if (k === "ArrowUp" || k === "PageUp" || (k === " " && e.shiftKey)) step = -1;
  else if (k === "Home") { mrGo(0); return; } else if (k === "End") { mrGo(MR.pages.length - 1); return; }
  if (step) {
    e.preventDefault();
    // fit-width pages scroll first, then turn
    const pg = $("#mpage");
    if (pg && (k === "ArrowDown" || k === "ArrowUp" || k === " ") && pg.scrollHeight > pg.clientHeight + 2) {
      const atEnd = step > 0 ? pg.scrollTop + pg.clientHeight >= pg.scrollHeight - 2 : pg.scrollTop <= 0;
      if (!atEnd) { pg.scrollBy({ top: step * pg.clientHeight * 0.8, behavior: "smooth" }); return; }
    }
    mrTurn(step);
  }
}
function mrFullscreen() { (document.fullscreenElement ? document.exitFullscreen() : $("#reader").requestFullscreen()).catch(() => {}); }
async function mrChapters() {
  const p = $("#rpanel"); if (!p.classList.contains("hidden") && p.dataset.k === "mch") { p.classList.add("hidden"); return; }
  p.dataset.k = "mch"; p.classList.remove("hidden");
  if (!MR.chapters && MR.mid) { p.innerHTML = `<span class="spin"></span>`; const m = await api(`/api/manga/m/${MR.mid}`).catch(() => null); MR.chapters = m?.chapters || []; }
  const list = (MR.chapters || []).slice().reverse();
  p.innerHTML = `<h4>Chapters</h4><div class="toc">${list.map(c => `<a data-mc="${c.id}" class="${c.id === MR.id ? "on" : ""}" style="${c.read && c.id !== MR.id ? "opacity:.55" : ""}">${c.bookmark ? "🔖 " : ""}${esc(c.title)}${c.status === "done" ? ` <span style="color:var(--ok)">●</span>` : ""}</a>`).join("")}</div>`;
  $$("[data-mc]", p).forEach(a => a.onclick = () => { p.classList.add("hidden"); mrSave(true); mOpenChapter(+a.dataset.mc); });
  $(".toc a.on", p)?.scrollIntoView({ block: "center" });
}
function mrSettings() {
  const p = $("#rpanel"); if (!p.classList.contains("hidden") && p.dataset.k === "mset") { p.classList.add("hidden"); return; }
  p.dataset.k = "mset"; p.classList.remove("hidden");
  const seg = (k, val, opts) => `<div class="seg" data-mk="${k}" style="margin-bottom:12px">${opts.map(([v, l]) => `<button data-v="${v}" class="${String(v) === String(val) ? "on" : ""}">${l}</button>`).join("")}</div>`;
  const pg = paged();
  p.innerHTML = `<h4>Reading mode <span style="text-transform:none;letter-spacing:0;font-weight:400">— saved for this manga</span></h4>${seg("mode", MR.mode, MODES)}
    ${pg ? `<h4>Scale</h4>${seg("scale", mrp("scale", "screen"), [["screen", "Fit screen"], ["width", "Fit width"], ["height", "Fit height"], ["original", "Original"]])}
      <h4>Two pages side by side</h4>${seg("double", mrp("double", "auto"), [["auto", "On wide screens"], ["off", "Off"]])}
      ${seg("split", mrp("split", false), [[false, "Wide pages whole"], [true, "Split wide pages (narrow screens)"]])}`
      : `<h4>Side padding</h4>${seg("pad", mrp("pad", 0), [[0, "None"], [10, "10%"], [20, "20%"], [30, "30%"]])}
      ${seg("autonext", mrp("autonext", true), [[true, "Next chapter joins the strip"], [false, "Stop at chapter end"]])}`}
    <h4>Tap zones</h4>${seg("tap", mrp("tap", "lshape"), [["lshape", "L-shaped"], ["kindle", "Kindle-ish"], ["edge", "Edges"], ["lr", "Left & right"], ["off", "Off"]])}
    ${seg("invert", mrp("invert", false), [[false, "Normal"], [true, "Inverted"]])}
    <h4>Background</h4>${seg("bg", mrp("bg", "black"), [["black", "Black"], ["gray", "Gray"], ["dark", "Dark"], ["white", "White"]])}
    <h4>Other</h4>${seg("crop", mrp("crop", false), [[false, "Keep borders"], [true, "Crop borders"]])}
    ${seg("pnum", mrp("pnum", true), [[true, "Page number"], [false, "No page number"]])}
    ${seg("awake", mrp("awake", true), [[true, "Keep screen on"], [false, "Screen may sleep"]])}
    <h4>Default mode for new manga</h4>${seg("defmode", mrp("defmode", "auto"), [["auto", "Auto"], ...MODES.slice(0, 4)])}
    <div class="mu" style="font-size:12px;margin-top:6px">Auto: long strip for tall webtoon pages, right to left for the rest. Keys: ← → / Space turn pages, N/P chapters, F full screen, Ctrl + wheel zooms, double-tap zooms.</div>`;
  $$("[data-mk] button", p).forEach(b => b.onclick = async () => {
    const k = b.parentNode.dataset.mk; let v = b.dataset.v; v = v === "true" ? true : v === "false" ? false : isNaN(+v) ? v : +v;
    $$("button", b.parentNode).forEach(x => x.classList.toggle("on", x === b));
    if (k === "mode") {
      MR.mode = v;
      if (MR.mid) { const m = MG.manga.get(MR.mid); const reader = { ...(m?.reader || {}), mode: v }; if (m) m.reader = reader; post(`/api/manga/m/${MR.mid}/set`, { reader }).catch(() => {}); }
      const frac = MR.frac || 0; MR.chain = [MR.chain[MR.ci || 0] || MR.chain[0]]; MR.ci = 0; MR.trans = null;
      mrRender(frac); mrSettings(); mrSettings(); return;
    }
    setMRP(k, v);
    if (k === "bg") { applyMTheme(); return; }
    if (k === "awake") { keepAwake(v); return; }
    if (k === "defmode" || k === "autonext") return;
    if (k === "crop" || k === "split") { MR.proc.clear(); }
    if (strip()) mrRender(MR.frac || 0); else mrShow();
  });
}
async function mrBookmark() {
  const cur = MR.chain[MR.ci || 0] || MR.chain[0], it = MR.chapters?.find(c => c.id === cur.id);
  const on = !it?.bookmark;
  await post("/api/manga/chapters", { ids: [cur.id], action: on ? "bookmark" : "unbookmark" }).catch(e => toast(e.message));
  if (it) it.bookmark = on; mrTitle(); toast(on ? "Bookmarked" : "Bookmark removed", 1400);
}
addEventListener("resize", () => { if (MR.on && paged()) { clearTimeout(MR.rsT); MR.rsT = setTimeout(mrShow, 150); } });
