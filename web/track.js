// Tracking: AniList, MyAnimeList and Trakt — settings and the "Tracking" dialog on manga/show pages.
// Uses helpers from the main page: api, post, $, $$, esc, toast, S, mDialog (manga.js), popMenu.
"use strict";

const TRK_HELP = {
  anilist: r => `<ol class="trkhelp"><li>Open <a href="https://anilist.co/settings/developer" target="_blank">anilist.co/settings/developer</a> and press <b>Create New Client</b>.</li>
    <li>Name: <b>Lumen</b>. Redirect URL: <code class="cp">${esc(r)}</code></li><li>Save, then paste the <b>Client ID</b> (a number) below.</li></ol>`,
  mal: r => `<ol class="trkhelp"><li>Open <a href="https://myanimelist.net/apiconfig" target="_blank">myanimelist.net/apiconfig</a> and press <b>Create ID</b>.</li>
    <li>App Type: <b>other</b>. App Name: <b>Lumen</b>. App Redirect URL: <code class="cp">${esc(r)}</code>. Homepage: anything (e.g. https://github.com). Fill in the rest and submit.</li>
    <li>Paste the <b>Client ID</b> below (and the Client Secret only if MyAnimeList shows one).</li></ol>`,
  trakt: r => `<ol class="trkhelp"><li>Open <a href="https://trakt.tv/oauth/applications/new" target="_blank">trakt.tv/oauth/applications/new</a>.</li>
    <li>Name: <b>Lumen</b>. Redirect uri: <code class="cp">${esc(r)}</code>. Save.</li><li>Paste the <b>Client ID</b> and <b>Client Secret</b> below.</li></ol>`,
};
const TRK_WHAT = {
  anilist: "Manga and anime: link a title once, then reading or watching moves your progress forward.",
  mal: "Manga and anime, like AniList.",
  trakt: "Movies and shows from Discover are added to your Trakt history automatically — no linking needed.",
};

async function trackSettings(body) {
  let poll;
  const draw = async () => {
    const d = await api("/api/track").catch(() => null); if (!d || !body.isConnected) return clearInterval(poll);
    body.innerHTML = `${d.waiting ? `<div class="panel" style="margin-bottom:12px">⏳ ${d.waiting} update${d.waiting === 1 ? "" : "s"} waiting to be sent — they go out by themselves when you're online.</div>` : ""}
      ${d.services.map(x => `<div class="card2" data-svc="${x.id}"><h3>${esc(x.name)} ${x.connected ? `<span class="tag ok" style="position:static;margin-left:6px">connected${x.user ? " · " + esc(x.user) : ""}</span>` : ""}</h3>
        <div class="mu" style="font-size:13px;margin:6px 0 10px">${esc(TRK_WHAT[x.id])}</div>
        ${x.error ? `<div class="err" style="margin-bottom:8px">${esc(x.error)}</div>` : ""}
        ${x.connected ? `<div class="row">${x.id === "trakt" ? `<button class="sm" data-pull>↓ Mark what I watched on Trakt</button>` : ""}${S.who.local ? `<button class="sm ghost" data-off>Disconnect</button>` : ""}</div>`
        : !S.who.local ? `<div class="mu">Connect it on the PC.</div>` : `
          ${x.has_keys ? "" : TRK_HELP[x.id](x.redirect)}
          <div class="row" style="margin:8px 0"><input data-cid placeholder="Client ID${x.has_keys ? " (saved)" : ""}" class="grow" style="min-width:180px">
            ${x.id !== "anilist" ? `<input data-sec type="password" placeholder="Client Secret${x.id === "mal" ? " (if any)" : ""}${x.has_secret ? " (saved)" : ""}" class="grow" style="min-width:180px">` : ""}
            <button class="sm" data-keys>Save</button></div>
          ${x.has_keys ? `<div class="row"><button class="pri sm" data-go>Connect ${esc(x.name)}</button><a href="javascript:void 0" class="mu" style="font-size:13px" data-help>How do I make a key?</a></div><div data-helpbox style="display:none">${TRK_HELP[x.id](x.redirect)}</div>` : ""}
          <div data-msg class="mu" style="font-size:13.5px;margin-top:8px"></div>`}
      </div>`).join("")}`;
    $$("[data-svc]", body).forEach(card => {
      const id = card.dataset.svc, msg = $("[data-msg]", card);
      const q = sel => $(sel, card);
      if (q("[data-help]")) q("[data-help]").onclick = () => { const b = q("[data-helpbox]"); b.style.display = b.style.display ? "" : "none"; };
      $$(".cp", card).forEach(c => { c.title = "Click to copy"; c.onclick = () => navigator.clipboard?.writeText(c.textContent).then(() => toast("Copied")); });
      if (q("[data-keys]")) q("[data-keys]").onclick = async () => {
        const cid = q("[data-cid]").value.trim(); if (!cid) return toast("Paste the Client ID");
        try { await post(`/api/track/${id}/keys`, { client_id: cid, client_secret: q("[data-sec]")?.value || "" }); toast("Saved"); draw(); } catch (e) { toast(e.message); }
      };
      if (q("[data-go]")) q("[data-go]").onclick = async () => {
        try {
          const r = await post(`/api/track/${id}/connect`);
          if (r.code) msg.innerHTML = `Go to <a href="${esc(r.url)}" target="_blank" style="color:var(--ac)">${esc(r.url)}</a> and type this code:<div style="font-size:30px;font-weight:800;letter-spacing:5px;color:var(--ac);margin:6px 0">${esc(r.code)}</div>Waiting for you to approve…`;
          else msg.innerHTML = `Finish signing in in your browser (it just opened). <a href="${esc(r.url)}" target="_blank" style="color:var(--ac)">Open it again</a>`;
          clearInterval(poll); let n = 0;
          poll = setInterval(async () => {
            const s = await api("/api/track").catch(() => null); if (!body.isConnected || ++n > 200) return clearInterval(poll);
            const me = s?.services.find(z => z.id === id);
            if (me?.connected) { clearInterval(poll); toast(`${me.name} connected`); draw(); }
            else if (me?.error) { clearInterval(poll); draw(); }
          }, 3000);
        } catch (e) { msg.innerHTML = `<span class="err">${esc(e.message)}</span>`; }
      };
      if (q("[data-off]")) q("[data-off]").onclick = async () => { if (!confirm("Disconnect? Links to titles are kept for when you connect again.")) return; await post(`/api/track/${id}/disconnect`); draw(); };
      if (q("[data-pull]")) q("[data-pull]").onclick = async e => { e.target.disabled = true; try { const r = await post("/api/track/trakt/pull"); toast(r.marked ? `${r.marked} marked as watched` : "Nothing new from Trakt"); } catch (x) { toast(x.message); } e.target.disabled = false; };
    });
  };
  await draw();
}

const TRK_ST = [["current", "Watching / reading"], ["planning", "Plan to"], ["completed", "Completed"], ["paused", "Paused"], ["dropped", "Dropped"], ["repeating", "Re-watching / re-reading"]];

async function trackDialog(sourceId) {
  const d = document.createElement("div"); d.className = "mdlg";
  d.innerHTML = `<div class="box" style="width:min(560px,100%)"><h3>Tracking</h3><div id="trkbody"><div class="empty"><span class="spin"></span></div></div>
    <div class="row" style="justify-content:flex-end;margin-top:14px"><button id="trkclose">Close</button></div></div>`;
  document.body.append(d);
  const close = () => { d.remove(); };
  d.onclick = e => { if (e.target === d) close(); };
  $("#trkclose", d).onclick = close;
  d.addEventListener("keydown", e => { if (e.key === "Escape") close(); });
  const box = $("#trkbody", d);
  const draw = async () => {
    const t = await api(`/api/track/links/${sourceId}`).catch(e => ({ error: e.message })); if (!d.isConnected) return;
    if (t.error) { box.innerHTML = `<div class="err">${esc(t.error)}</div>`; return; }
    const kindWord = t.kind === "manga" ? "chapter" : "episode";
    const seasonName = s => s < 0 ? "" : s === 0 ? "Specials" : `Season ${s}`;
    const svcs = t.services.filter(x => t.kind === "manga" ? x.id !== "trakt" : true);
    box.innerHTML = svcs.map(x => {
      if (x.id === "trakt") return `<div class="trkcard"><b>Trakt</b><div class="mu" style="font-size:13px">${!x.connected ? "Not connected." : t.imdb ? "✓ Synced automatically — what you watch here goes into your Trakt history." : "Only movies and shows from Discover (with an IMDb id) go to Trakt."}</div></div>`;
      const mine = t.links.filter(l => l.service === x.id);
      return `<div class="trkcard"><div class="row"><b class="grow">${esc(x.name)}</b>${x.connected ? `<button class="sm" data-add="${x.id}">＋ ${mine.length ? "Link another season" : "Link"}</button>` : ""}</div>
        ${!x.connected ? `<div class="mu" style="font-size:13px">Not connected. ${S.who.local ? `<a href="#/advanced?cat=tracking" style="color:var(--ac)">Set it up</a>` : "Set it up on the PC."}</div>` : ""}
        ${mine.map(l => `<div class="trklink" data-l="${l.id}">
          <div class="ci" style="background-image:${cssUrl(l.cover)}"></div>
          <div style="min-width:0;flex:1"><div><b>${esc(l.title)}</b> ${seasonName(l.season) ? `<span class="mu">· ${seasonName(l.season)}</span>` : ""}</div>
            <div class="row" style="margin-top:6px;gap:6px">
              <select data-st>${TRK_ST.map(([k, n]) => `<option value="${k}" ${k === l.status ? "selected" : ""}>${n}</option>`).join("")}${l.status ? "" : `<option selected value="">—</option>`}</select>
              <span class="mu">${kindWord}</span><input data-pr type="number" min="0" step="1" value="${l.progress}" style="width:70px"><span class="mu">/ ${l.total || "?"}</span>
              <span class="mu">score</span><input data-sc type="number" min="0" max="10" step="0.5" value="${l.score || ""}" placeholder="–" style="width:60px">
            </div>
            <div class="mu" style="font-size:12px;margin-top:4px">${l.error ? `<span class="err">${esc(l.error)}</span>` : l.waiting ? "⏳ waiting to be sent" : l.synced_at ? "Up to date" : ""}</div></div>
          <button class="icon sm" data-lm="${l.id}" title="More">⋯</button></div>`).join("")}</div>`;
    }).join("") || `<div class="mu">No trackers for this.</div>`;
    $$("[data-l]", box).forEach(row => {
      const lid = row.dataset.l;
      const save = async patch => { try { await post(`/api/track/link/${lid}`, patch); toast("Updated"); } catch (e) { toast(e.message + " — it'll be sent when you're online", 5000); } draw(); };
      $("[data-st]", row).onchange = e => save({ status: e.target.value });
      $("[data-pr]", row).onchange = e => save({ progress: +e.target.value });
      $("[data-sc]", row).onchange = e => save({ score: +e.target.value || 0 });
    });
    $$("[data-lm]", box).forEach(b => b.onclick = e => {
      e.stopPropagation(); const l = t.links.find(x => x.id === +b.dataset.lm);
      popMenu(b, [["↻ Refresh (and mark what I finished there)", async () => { try { const r = await post(`/api/track/link/${l.id}/refresh`); toast(r.marked ? `${r.marked} ${kindWord}s marked from ${l.service === "mal" ? "MyAnimeList" : "AniList"}` : "Up to date"); } catch (x) { toast(x.message); } draw(); }],
        ...(l.url ? [["🔗 Open on the site", () => open(l.url, "_blank")]] : []),
        ["✕ Unlink", async () => { await api(`/api/track/link/${l.id}`, { method: "DELETE" }); draw(); }, true]]);
    });
    $$("[data-add]", box).forEach(b => b.onclick = () => searchView(b.dataset.add, t));
  };
  const searchView = (svc, t) => {
    const kind = t.kind === "manga" ? "manga" : "anime";
    box.innerHTML = `<div class="row" style="margin-bottom:10px"><a href="javascript:void 0" id="trkback" class="mu">‹ Back</a></div>
      <div class="addbar"><input id="trkq" class="grow" value="${esc(t.title)}"><button class="pri" id="trkgo">Search</button></div>
      ${t.kind !== "manga" && t.seasons.length > 1 ? `<div class="row" style="margin:8px 0"><span class="mu">For</span><select id="trkse"><option value="-1">The whole show</option>${t.seasons.map(s => `<option value="${s}">Season ${s}</option>`).join("")}</select>
        <span class="mu" style="font-size:12.5px">Anime sites often list each season separately.</span></div>` : ""}
      <div id="trkres" style="margin-top:10px"></div>`;
    $("#trkback", box).onclick = draw;
    const go = async () => {
      const r = $("#trkres", box); r.innerHTML = `<span class="spin"></span>`;
      try {
        const list = await api(`/api/track/search?svc=${svc}&kind=${kind}&q=${encodeURIComponent($("#trkq", box).value)}`);
        r.innerHTML = list.length ? list.map((m, i) => `<div class="trklink pick" data-i="${i}"><div class="ci" style="background-image:${cssUrl(m.cover)}"></div>
          <div style="min-width:0"><b>${esc(m.title)}</b><div class="mu" style="font-size:12.5px">${[m.alt && m.alt !== m.title ? m.alt : "", m.format, m.year, m.total ? `${m.total} ${kind === "manga" ? "chapters" : "episodes"}` : ""].filter(Boolean).map(esc).join(" · ")}</div></div></div>`).join("")
          : `<div class="mu">Nothing found — try another name.</div>`;
        $$("[data-i]", r).forEach(el => el.onclick = async () => {
          el.style.opacity = .5;
          try {
            const res = await post("/api/track/links", { source: sourceId, season: +($("#trkse", box)?.value ?? -1), service: svc, remote: list[+el.dataset.i] });
            toast(res.marked ? `Linked — ${res.marked} ${t.kind === "manga" ? "chapters" : "episodes"} marked from your list` : "Linked");
          } catch (e) { toast(e.message, 6000); }
          draw();
        });
      } catch (e) { r.innerHTML = `<div class="err">${esc(e.message)}</div>`; }
    };
    $("#trkgo", box).onclick = go; $("#trkq", box).onkeydown = e => { if (e.key === "Enter") go(); };
    go();
  };
  draw();
}
