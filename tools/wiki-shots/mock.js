// Runs in the page before app.js: a stand-in for the Rust side (window.__TAURI__).
// Every answer comes from the scene's `cfg`; a command without an answer is a console
// error, which fails the run.
module.exports = function installMock(cfg) {
  const listeners = {};
  window.__shot = {
    emit(name, payload) { (listeners[name] || []).forEach((fn) => fn({ payload })); },
  };
  try {
    if (cfg.welcome) localStorage.removeItem("welcomed");
    else localStorage.setItem("welcomed", "1");
  } catch (_) { /* no storage */ }

  const clone = (v) => (v === undefined ? null : JSON.parse(JSON.stringify(v)));
  const never = () => new Promise(() => {});
  const answers = {
    overview: () => clone(cfg.ov),
    latest: ({ id }) => (cfg.latest[id] ? clone(cfg.latest[id]) : Promise.reject("No release on this channel yet.")),
    launcher_update_check: () => clone(cfg.launcherUpdate),
    crash_check: () => clone(cfg.crashes || []),
    crash_ack: () => null,
    install_mod: () => never(),
    play: () => null,
    steam_entry_preview: () => clone(cfg.steamEntry),
    steam_setup: () => never(),
    add_to_steam: () => never(),
    previous_release: () => clone(cfg.previous),
    logs_view: () => clone(cfg.logs),
    make_log_bundle: () => null,
    send_log_bundle: () => cfg.reportCode,
    pc_check: () => clone(cfg.pcCheck),
    open_folder: () => null,
    open_release_page: () => null,
  };

  window.__TAURI__ = {
    core: {
      invoke(cmd, args) {
        const fn = answers[cmd];
        if (!fn) {
          console.error(`wiki-shots mock: no answer for invoke("${cmd}")`);
          return Promise.reject("not mocked: " + cmd);
        }
        try { return Promise.resolve(fn(args || {})); } catch (e) { return Promise.reject(e); }
      },
    },
    event: { listen: (name, fn) => { (listeners[name] = listeners[name] || []).push(fn); return Promise.resolve(() => {}); } },
    dialog: { open: () => Promise.resolve(null) },
    app: { getVersion: () => Promise.resolve(cfg.appVersion) },
  };
};
