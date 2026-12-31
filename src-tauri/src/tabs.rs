//! Tab management: each browser tab is a child webview of the main window.
//!
//! Trust boundary note (docs/SECURITY.md): tab webviews render HOSTILE web
//! content (Zone 3). Their IPC surface is limited by capabilities/tabs.json to
//! exactly two commands, both scoped to the calling webview's own identity:
//!   - report_page_meta: a tab describing its own title/favicon/url (same
//!     power a page already has via document.title — display data only)
//!   - report_shortcut: forwards allowlisted keyboard shortcuts so Ctrl+K etc.
//!     work while page content has focus (UI signals only, active tab only)
//! Identity comes from the IPC channel (webview label), never from arguments.

use std::collections::HashMap;
use std::sync::Mutex;

use serde::Serialize;
use tauri::webview::{PageLoadEvent, WebviewBuilder};
use tauri::{AppHandle, Emitter, LogicalPosition, LogicalSize, Manager, Runtime, Url, WebviewUrl};

pub const CHROME_LABEL: &str = "chrome";
const TAB_PREFIX: &str = "tab-";
const ALLOWED_SHORTCUTS: &[&str] = &[
    "new-tab",
    "close-tab",
    "next-tab",
    "prev-tab",
    "palette",
    "address",
    "sidebar",
    "audit",
    "library",
    "reload",
];

#[derive(Clone, Serialize)]
pub struct TabInfo {
    pub id: String,
    pub url: String,
    pub title: String,
    pub favicon: Option<String>,
    pub loading: bool,
    /// Id of the group this tab belongs to, if any. Session-only.
    pub group: Option<String>,
}

/// A tab group — a coloured, optionally-collapsed label a set of tabs share.
/// Purely a tab-strip concept: grouping never changes webview visibility (only
/// the active tab is ever shown), so it stays clear of the layout/lock path.
#[derive(Clone, Serialize)]
pub struct TabGroup {
    pub id: String,
    pub name: String,
    /// A colour id the frontend maps to a palette (e.g. "teal"/"blue"/…).
    pub color: String,
    pub collapsed: bool,
}

/// Height of the chrome bar (tab strip + address bar) in logical px.
///
/// Layout model: the chrome webview is ALWAYS the full window and sits at the
/// bottom of the z-order. Tab webviews are opaque and sit on top, inset from
/// the top by `bar_height` and from the right by `sidebar_width`. So the only
/// chrome visible is where no tab covers it: the top bar always, and the right
/// sidebar column when it's open. Full-window overlays (palette/settings) set
/// `expanded`, which hides the active tab so the chrome modal shows through.
const DEFAULT_BAR_HEIGHT: f64 = 84.0;

pub struct TabState {
    tabs: HashMap<String, TabInfo>,
    order: Vec<String>,
    /// Tab groups, in creation order. Session-only (not persisted in v1).
    groups: Vec<TabGroup>,
    active: Option<String>,
    bar_height: f64,
    /// Right inset for the AI sidebar (0 when closed).
    sidebar_width: f64,
    /// When true the active tab is hidden so a full-window chrome overlay
    /// (command palette / settings) is visible.
    expanded: bool,
    counter: u64,
    /// Monotonic id source for groups.
    group_counter: u64,
}

impl Default for TabState {
    fn default() -> Self {
        Self {
            tabs: HashMap::new(),
            order: Vec::new(),
            groups: Vec::new(),
            active: None,
            bar_height: DEFAULT_BAR_HEIGHT,
            sidebar_width: 0.0,
            expanded: false,
            counter: 0,
            group_counter: 0,
        }
    }
}

#[derive(Default)]
pub struct TabManager(pub Mutex<TabState>);

#[derive(Clone, Serialize)]
struct Snapshot {
    tabs: Vec<TabInfo>,
    groups: Vec<TabGroup>,
    active: Option<String>,
}

fn snapshot(state: &TabState) -> Snapshot {
    Snapshot {
        tabs: state
            .order
            .iter()
            .filter_map(|id| state.tabs.get(id).cloned())
            .collect(),
        groups: state.groups.clone(),
        active: state.active.clone(),
    }
}

fn emit_tabs<R: Runtime>(app: &AppHandle<R>, state: &TabState) {
    let _ = app.emit_to(CHROME_LABEL, "tabs:changed", snapshot(state));
}

/// Colour ids new groups cycle through (the frontend maps these to a palette).
const GROUP_COLORS: &[&str] = &[
    "teal", "blue", "purple", "pink", "red", "orange", "yellow", "green",
];

/// Drop any group that no longer has member tabs. Called after a tab is closed
/// or moved out of a group, so empty group headers never linger.
fn prune_empty_groups(state: &mut TabState) {
    let used: std::collections::HashSet<String> =
        state.tabs.values().filter_map(|t| t.group.clone()).collect();
    state.groups.retain(|g| used.contains(&g.id));
}

/// Zone 1 boundary check: privileged commands may only be invoked from the
/// chrome UI webview. Enforced in code so it holds even if the capability
/// files are misconfigured — hostile tab webviews can never drive the browser.
pub(crate) fn require_chrome<R: Runtime>(webview: &tauri::Webview<R>) -> Result<(), String> {
    if webview.label() == CHROME_LABEL {
        Ok(())
    } else {
        Err("permission denied: privileged command outside chrome webview".into())
    }
}

fn parse_navigable_url(input: &str) -> Result<Url, String> {
    let url = Url::parse(input).map_err(|e| format!("invalid url: {e}"))?;
    match url.scheme() {
        "http" | "https" | "about" => Ok(url),
        other => Err(format!("scheme '{other}' is not allowed")),
    }
}

/// Injected into every tab webview. Reports page metadata (main frame only)
/// and forwards allowlisted keyboard shortcuts. Anything else it might try to
/// invoke is rejected by the capability ACL.
const REPORT_SCRIPT: &str = r#"
(function () {
  if (window.__VAULT_REPORTER__) return;
  window.__VAULT_REPORTER__ = true;
  var invoke = function (cmd, args) {
    try {
      if (window.__TAURI_INTERNALS__) {
        window.__TAURI_INTERNALS__.invoke(cmd, args).catch(function () {});
      }
    } catch (e) {}
  };
  var isTop = true;
  try { isTop = window.top === window.self; } catch (e) { isTop = false; }

  if (isTop) {
    var reportMeta = function () {
      var favicon = null;
      try {
        var links = document.querySelectorAll('link[rel~="icon"]');
        if (links.length) favicon = links[links.length - 1].href;
        else favicon = location.origin + '/favicon.ico';
      } catch (e) {}
      invoke('report_page_meta', {
        title: document.title || location.hostname || location.href,
        favicon: favicon,
        url: location.href
      });
    };
    document.addEventListener('DOMContentLoaded', function () {
      reportMeta();
      var titleEl = document.querySelector('title');
      if (titleEl) {
        new MutationObserver(reportMeta).observe(titleEl, { childList: true });
      }
    });
    window.addEventListener('load', reportMeta);
    window.addEventListener('popstate', reportMeta);
    var wrapHistory = function (name) {
      var orig = history[name];
      history[name] = function () {
        var r = orig.apply(this, arguments);
        setTimeout(reportMeta, 0);
        return r;
      };
    };
    wrapHistory('pushState');
    wrapHistory('replaceState');

    // ---- Selection quick-actions (brief item 10) --------------------------
    // A tiny in-page menu near a non-trivial text selection. It's rendered
    // INSIDE the tab (not chrome) because the opaque tab webview sits on top of
    // chrome — a chrome-drawn menu over the page would be hidden. The menu's
    // only power is to forward an allowlisted action + the user's own selected
    // text to `report_selection`; chrome then runs it as quoted DATA.
    var menu = null;
    var removeMenu = function () {
      if (menu) { menu.remove(); menu = null; }
    };
    var runAction = function (action, text) {
      removeMenu();
      invoke('report_selection', { action: action, text: text });
    };
    var showMenu = function (rect, text) {
      removeMenu();
      menu = document.createElement('div');
      menu.setAttribute('data-vault-selection-menu', '1');
      // Inline styles + huge z-index so page CSS can't hide or restyle it.
      menu.style.cssText = [
        'position:fixed',
        'z-index:2147483647',
        'display:flex',
        'gap:2px',
        'padding:3px',
        'border-radius:8px',
        'background:#1b1d22',
        'border:1px solid #33363d',
        'box-shadow:0 4px 16px rgba(0,0,0,.45)',
        'font:12px system-ui,-apple-system,sans-serif',
        'user-select:none',
        '-webkit-user-select:none'
      ].join(';');
      var top = rect.top - 40;
      if (top < 4) top = rect.bottom + 8;
      var left = rect.left;
      if (left < 4) left = 4;
      if (left > window.innerWidth - 220) left = window.innerWidth - 220;
      menu.style.top = top + 'px';
      menu.style.left = left + 'px';
      var actions = [['Summarize','summarize'],['Explain','explain'],['Translate','translate']];
      actions.forEach(function (a) {
        var b = document.createElement('button');
        b.textContent = a[0];
        b.style.cssText = 'all:unset;cursor:pointer;color:#e6e7ea;padding:5px 9px;border-radius:5px';
        b.addEventListener('mouseenter', function () { b.style.background = '#2a2d34'; });
        b.addEventListener('mouseleave', function () { b.style.background = 'transparent'; });
        // mousedown (not click) so it fires before the selection is cleared.
        b.addEventListener('mousedown', function (e) {
          e.preventDefault();
          e.stopPropagation();
          runAction(a[1], text);
        }, true);
        menu.appendChild(b);
      });
      document.documentElement.appendChild(menu);
    };
    var maybeShowMenu = function () {
      var sel = window.getSelection && window.getSelection();
      if (!sel || sel.isCollapsed) { removeMenu(); return; }
      var text = String(sel).trim();
      // Ignore trivial or absurdly long selections.
      if (text.length < 3 || text.length > 4000) { removeMenu(); return; }
      // Don't offer the menu on our own menu.
      if (sel.anchorNode && menu && menu.contains(sel.anchorNode)) return;
      var range = sel.getRangeAt(0);
      var rect = range.getBoundingClientRect();
      if (!rect || (rect.width === 0 && rect.height === 0)) { removeMenu(); return; }
      showMenu(rect, text);
    };
    // mouseup catches drag-selection; selectionchange catches keyboard/dblclick.
    document.addEventListener('mouseup', function () { setTimeout(maybeShowMenu, 0); }, true);
    document.addEventListener('selectionchange', function () {
      var sel = window.getSelection && window.getSelection();
      if (!sel || sel.isCollapsed) removeMenu();
    });
    // Tear the menu down when the context shifts out from under it.
    window.addEventListener('scroll', removeMenu, true);
    window.addEventListener('blur', removeMenu);
    document.addEventListener('mousedown', function (e) {
      if (menu && !menu.contains(e.target)) removeMenu();
    }, true);

    // ---- "Open in new tab" links ------------------------------------------
    // A layered child webview has NO native new-window handling, so links that
    // open in a new tab/window (target=_blank, Ctrl/Cmd-click, middle-click)
    // and window.open() are otherwise DEAD — this is why search-result links
    // (which are usually target=_blank) did nothing. Route them to a real Vault
    // tab. Only the USER's own gesture triggers this: it's ordinary browsing,
    // not an AI action, so it never touches the Gate. The URL is re-validated
    // (http/https only, active-tab only) in Rust before a tab is opened.
    var openInNewTab = function (raw) {
      if (!raw) return;
      var abs;
      try { abs = new URL(String(raw), location.href).href; } catch (e) { return; }
      if (!/^https?:/i.test(abs)) return;
      invoke('report_open_url', { url: abs });
    };
    var anchorFor = function (t) {
      return t && t.closest ? t.closest('a[href]') : null;
    };
    var interesting = function (a) {
      // Skip in-page (#…) and javascript: links — let the page handle those.
      var href = a.getAttribute('href') || '';
      return href && href.charAt(0) !== '#' && !/^javascript:/i.test(href);
    };
    document.addEventListener('click', function (e) {
      if (e.defaultPrevented || e.button !== 0) return;
      var a = anchorFor(e.target);
      if (!a || (a.target !== '_blank' && !e.ctrlKey && !e.metaKey)) return;
      if (!interesting(a)) return;
      e.preventDefault();
      openInNewTab(a.href);
    }, true);
    document.addEventListener('auxclick', function (e) {
      if (e.button !== 1) return;
      var a = anchorFor(e.target);
      if (!a || !interesting(a)) return;
      e.preventDefault();
      openInNewTab(a.href);
    }, true);
    // window.open had no effect before; routing it to a tab is a net gain. Gate
    // on user activation so a page can't spawn tabs on its own (popup-spam).
    window.open = function (url) {
      try {
        if (!navigator.userActivation || navigator.userActivation.isActive) {
          openInNewTab(url);
        }
      } catch (e) {}
      return { focus: function () {}, blur: function () {}, close: function () {}, closed: false };
    };
  }

  window.addEventListener('keydown', function (e) {
    if (!e.ctrlKey) return;
    var action = null;
    var key = e.key.toLowerCase();
    if (key === 't' && !e.shiftKey) action = 'new-tab';
    else if (key === 'w' && !e.shiftKey) action = 'close-tab';
    else if (key === 'tab') action = e.shiftKey ? 'prev-tab' : 'next-tab';
    else if (key === 'k' && !e.shiftKey) action = 'palette';
    else if (key === 'l' && !e.shiftKey) action = 'address';
    else if (key === '/' ) action = 'sidebar';
    else if (key === 'a' && e.shiftKey) action = 'audit';
    else if (key === 'h' && !e.shiftKey) action = 'library';
    if (action) {
      e.preventDefault();
      e.stopPropagation();
      invoke('report_shortcut', { action: action });
    }
  }, true);
})();
"#;

/// WebView2 child webviews can composite black until the first user
/// interaction. Poking the controller after creation/navigation forces the
/// first paint (standard WebView2 fix for hosted-in-child-HWND setups).
fn nudge_repaint<R: Runtime>(webview: &tauri::Webview<R>) {
    #[cfg(windows)]
    {
        let _ = webview.with_webview(|platform_webview| unsafe {
            let controller = platform_webview.controller();
            let _ = controller.NotifyParentWindowPositionChanged();
        });
    }
}

/// Turn off WebView2's built-in password autosave + general autofill for a tab.
/// Vault has its own keyring-backed vault; letting the underlying Edge engine
/// silently save credentials into its profile would both duplicate that and
/// leave secrets in a store the user can't see or control from Vault.
fn disable_autofill<R: Runtime>(webview: &tauri::Webview<R>) {
    #[cfg(windows)]
    {
        use webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2Settings4;
        use windows_core::Interface;
        let _ = webview.with_webview(|pv| unsafe {
            if let Ok(core) = pv.controller().CoreWebView2() {
                if let Ok(settings) = core.Settings() {
                    if let Ok(s4) = settings.cast::<ICoreWebView2Settings4>() {
                        let _ = s4.SetIsPasswordAutosaveEnabled(false);
                        let _ = s4.SetIsGeneralAutofillEnabled(false);
                    }
                }
            }
        });
    }
}

/// Clear the WebView2 browsing data (cookies / disk cache / DOM storage) shared
/// by all tabs. History itself lives in SQLite and is cleared separately
/// (`clear_history`); this handles the state WebView2 owns on disk. Chrome-only.
/// Windows-only; a no-op elsewhere. Fire-and-forget: WebView2 clears async and
/// we don't block the UI on it.
#[tauri::command]
pub fn clear_browsing_data<R: Runtime>(
    app: AppHandle<R>,
    webview: tauri::Webview<R>,
    cookies: bool,
    cache: bool,
    storage: bool,
) -> Result<(), String> {
    require_chrome(&webview)?;
    #[cfg(windows)]
    clear_webview2_data(&app, cookies, cache, storage);
    #[cfg(not(windows))]
    let _ = (&app, cookies, cache, storage);
    Ok(())
}

#[cfg(windows)]
fn clear_webview2_data<R: Runtime>(app: &AppHandle<R>, cookies: bool, cache: bool, storage: bool) {
    use webview2_com::Microsoft::Web::WebView2::Win32::{
        ICoreWebView2Profile2, ICoreWebView2_13, COREWEBVIEW2_BROWSING_DATA_KINDS,
        COREWEBVIEW2_BROWSING_DATA_KINDS_ALL_DOM_STORAGE,
        COREWEBVIEW2_BROWSING_DATA_KINDS_COOKIES, COREWEBVIEW2_BROWSING_DATA_KINDS_DISK_CACHE,
    };
    use webview2_com::ClearBrowsingDataCompletedHandler;
    use windows_core::Interface;

    let mut mask = COREWEBVIEW2_BROWSING_DATA_KINDS(0);
    if cookies {
        mask |= COREWEBVIEW2_BROWSING_DATA_KINDS_COOKIES;
    }
    if cache {
        mask |= COREWEBVIEW2_BROWSING_DATA_KINDS_DISK_CACHE;
    }
    if storage {
        mask |= COREWEBVIEW2_BROWSING_DATA_KINDS_ALL_DOM_STORAGE;
    }
    if mask.0 == 0 {
        return;
    }

    // All webviews share one profile, so any of them can clear it; the chrome
    // webview is always present.
    let Some(chrome) = app.get_webview(CHROME_LABEL) else {
        return;
    };
    let _ = chrome.with_webview(move |pv| unsafe {
        let core = match pv.controller().CoreWebView2() {
            Ok(c) => c,
            Err(_) => return,
        };
        let v13 = match core.cast::<ICoreWebView2_13>() {
            Ok(v) => v,
            Err(_) => return,
        };
        let profile = match v13.Profile() {
            Ok(p) => p,
            Err(_) => return,
        };
        let profile2 = match profile.cast::<ICoreWebView2Profile2>() {
            Ok(p) => p,
            Err(_) => return,
        };
        let handler = ClearBrowsingDataCompletedHandler::create(Box::new(move |_hr| Ok(())));
        let _ = profile2.ClearBrowsingData(mask, &handler);
    });
}

/// Immutable snapshot of the fields layout needs, copied out of the mutex so
/// no lock is held while calling into the webviews.
struct LayoutView {
    order: Vec<String>,
    active: Option<String>,
    bar_height: f64,
    sidebar_width: f64,
    expanded: bool,
}

/// Re-applies webview geometry. The chrome webview is always the full window
/// (bottom layer); the active tab is inset by `bar_height` (top) and
/// `sidebar_width` (right), revealing the chrome bar and sidebar around it.
/// When `expanded`, the active tab is hidden so a full-window chrome overlay
/// (palette/settings) shows through — sibling webviews are opaque and can't be
/// composited across.
///
/// IMPORTANT: this touches native webviews (set_size/show/hide), which pump the
/// Windows message loop and can re-enter our own IPC/page-load handlers. It must
/// therefore run with NO TabManager lock held — hence it takes a plain snapshot.
fn layout_all<R: Runtime>(app: &AppHandle<R>, view: &LayoutView) {
    let Some(window) = app.get_window("main") else {
        return;
    };
    let (Ok(scale), Ok(inner)) = (window.scale_factor(), window.inner_size()) else {
        return;
    };
    let size = inner.to_logical::<f64>(scale);
    if let Some(chrome) = app.get_webview(CHROME_LABEL) {
        let _ = chrome.set_position(LogicalPosition::new(0.0, 0.0));
        let _ = chrome.set_size(LogicalSize::new(size.width.max(1.0), size.height.max(1.0)));
    }
    let content_w = (size.width - view.sidebar_width).max(1.0);
    let content_h = (size.height - view.bar_height).max(1.0);
    for label in &view.order {
        if let Some(webview) = app.get_webview(label) {
            let _ = webview.set_position(LogicalPosition::new(0.0, view.bar_height));
            let _ = webview.set_size(LogicalSize::new(content_w, content_h));
            let is_active = Some(label.as_str()) == view.active.as_deref();
            // Active tab hidden while an overlay is expanded; inactive tabs
            // always hidden.
            if is_active && !view.expanded {
                let _ = webview.show();
            } else {
                let _ = webview.hide();
            }
        }
    }
}

/// Re-applies layout + visibility from the current state. Used everywhere a
/// tab is added/removed/activated and on window resize, so geometry and
/// show/hide logic live in exactly one place. The lock is released before any
/// webview call to avoid re-entrant deadlocks (see layout_all).
pub fn relayout<R: Runtime>(app: &AppHandle<R>) {
    let view = {
        let manager = app.state::<TabManager>();
        let state = manager.0.lock().unwrap();
        LayoutView {
            order: state.order.clone(),
            active: state.active.clone(),
            bar_height: state.bar_height,
            sidebar_width: state.sidebar_width,
            expanded: state.expanded,
        }
    };
    layout_all(app, &view);
    // Give OS keyboard focus to whatever is now on top: the chrome webview
    // when an overlay is expanded (so the palette input receives keys even
    // when Ctrl+K was forwarded from a focused tab), else the active tab.
    let focus_label = if view.expanded {
        Some(CHROME_LABEL.to_string())
    } else {
        view.active.clone()
    };
    if let Some(label) = focus_label {
        if let Some(webview) = app.get_webview(&label) {
            let _ = webview.set_focus();
        }
    }
}

#[tauri::command]
pub async fn create_tab<R: Runtime>(
    app: AppHandle<R>,
    webview: tauri::Webview<R>,
    url: Option<String>,
) -> Result<String, String> {
    require_chrome(&webview)?;
    open_tab_internal(&app, url.as_deref())
}

/// Open a new tab from the TRUSTED core, WITHOUT a chrome-webview caller.
///
/// This is the ONLY sanctioned way for Zone 1 code (specifically the firewall
/// Gate, after the user approves an `open_url`) to create a tab. It is NOT a
/// Tauri command — the model can't reach it. `create_tab` is a thin
/// chrome-gated wrapper over this. The URL is re-validated here.
pub(crate) fn open_tab_internal<R: Runtime>(
    app: &AppHandle<R>,
    url: Option<&str>,
) -> Result<String, String> {
    let target = match url {
        Some(u) if !u.is_empty() => parse_navigable_url(u)?,
        _ => Url::parse("about:blank").unwrap(),
    };
    // A blank new tab has nothing to fetch, and about:blank never fires an
    // on_page_load `Finished` event — so if we marked it loading it would spin
    // forever. Only a real URL starts in the loading state.
    let is_blank = target.as_str() == "about:blank";
    let manager = app.state::<TabManager>();

    let window = app.get_window("main").ok_or("main window not found")?;

    // Register the tab entry before add_child so on_page_load finds it.
    let (label, bar_height) = {
        let mut state = manager.0.lock().unwrap();
        state.counter += 1;
        let label = format!("{TAB_PREFIX}{}", state.counter);
        state.tabs.insert(
            label.clone(),
            TabInfo {
                id: label.clone(),
                url: target.to_string(),
                title: target.host_str().unwrap_or("New tab").to_string(),
                favicon: None,
                loading: !is_blank,
                group: None,
            },
        );
        (label, state.bar_height)
    };

    let scale = window.scale_factor().map_err(|e| e.to_string())?;
    let win = window
        .inner_size()
        .map_err(|e| e.to_string())?
        .to_logical::<f64>(scale);

    let builder = WebviewBuilder::new(&label, WebviewUrl::External(target))
        .initialization_script(REPORT_SCRIPT)
        .on_page_load(|webview, payload| {
            let app = webview.app_handle().clone();
            let manager = app.state::<TabManager>();
            let finished = matches!(payload.event(), PageLoadEvent::Finished);
            let title = {
                let mut state = manager.0.lock().unwrap();
                if let Some(tab) = state.tabs.get_mut(webview.label()) {
                    tab.loading = !finished;
                    tab.url = payload.url().to_string();
                }
                // Mutable borrow ended; now read the title and notify the UI.
                let title = state
                    .tabs
                    .get(webview.label())
                    .map(|t| t.title.clone())
                    .unwrap_or_default();
                emit_tabs(&app, &state);
                title
            };
            // Record the visit AFTER releasing the TabManager lock (never hold
            // it across another lock — see relayout). The real <title> arrives
            // shortly after via report_page_meta, which updates this row.
            if finished {
                let db = app.state::<crate::storage::Db>();
                let conn = db.0.lock().unwrap();
                crate::storage::record_visit(&conn, payload.url().as_str(), &title);
                drop(conn);
                nudge_repaint(&webview);
            }
        });

    let new_webview = window
        .add_child(
            builder,
            LogicalPosition::new(0.0, bar_height),
            LogicalSize::new(win.width, (win.height - bar_height).max(1.0)),
        )
        .map_err(|e| e.to_string())?;
    nudge_repaint(&new_webview);
    disable_autofill(&new_webview);

    {
        let mut state = manager.0.lock().unwrap();
        state.order.push(label.clone());
        state.active = Some(label.clone());
        emit_tabs(app, &state);
    }
    relayout(app);
    Ok(label)
}

#[tauri::command]
pub async fn close_tab<R: Runtime>(
    app: AppHandle<R>,
    webview: tauri::Webview<R>,
    manager: tauri::State<'_, TabManager>,
    id: String,
) -> Result<(), String> {
    require_chrome(&webview)?;
    if let Some(target) = app.get_webview(&id) {
        let _ = target.close();
    }
    let now_empty = {
        let mut state = manager.0.lock().unwrap();
        state.tabs.remove(&id);
        let idx = state.order.iter().position(|l| l == &id);
        state.order.retain(|l| l != &id);
        if state.active.as_deref() == Some(id.as_str()) {
            state.active = idx
                .and_then(|i| state.order.get(i).or_else(|| state.order.last()))
                .cloned();
        }
        prune_empty_groups(&mut state);
        emit_tabs(&app, &state);
        state.order.is_empty()
    };
    // A browser should always have at least one tab — closing the last one
    // opens a fresh blank tab rather than leaving an empty window.
    if now_empty {
        create_tab(app.clone(), webview, None).await?;
    } else {
        relayout(&app);
    }
    Ok(())
}

#[tauri::command]
pub async fn activate_tab<R: Runtime>(
    app: AppHandle<R>,
    webview: tauri::Webview<R>,
    manager: tauri::State<'_, TabManager>,
    id: String,
) -> Result<(), String> {
    require_chrome(&webview)?;
    {
        let mut state = manager.0.lock().unwrap();
        if !state.tabs.contains_key(&id) {
            return Err("no such tab".into());
        }
        state.active = Some(id);
        emit_tabs(&app, &state);
    }
    relayout(&app);
    Ok(())
}

// ---- Tab groups ----------------------------------------------------------
// All chrome-only, all synchronous: grouping mutates state and emits a fresh
// snapshot but never touches webview geometry (only the active tab is ever
// shown), so none of these go near the layout/lock deadlock path.

/// Create a group, optionally seeding it with a tab, and return its id.
#[tauri::command]
pub fn create_group<R: Runtime>(
    app: AppHandle<R>,
    webview: tauri::Webview<R>,
    manager: tauri::State<'_, TabManager>,
    tab_id: Option<String>,
) -> Result<String, String> {
    require_chrome(&webview)?;
    let mut state = manager.0.lock().unwrap();
    state.group_counter += 1;
    let id = format!("grp-{}", state.group_counter);
    let color =
        GROUP_COLORS[(state.group_counter as usize - 1) % GROUP_COLORS.len()].to_string();
    let name = format!("Group {}", state.groups.len() + 1);
    state.groups.push(TabGroup {
        id: id.clone(),
        name,
        color,
        collapsed: false,
    });
    if let Some(tid) = tab_id {
        if let Some(t) = state.tabs.get_mut(&tid) {
            t.group = Some(id.clone());
        }
    }
    emit_tabs(&app, &state);
    Ok(id)
}

/// Move a tab into a group (Some) or ungroup it (None). Empty groups are pruned.
#[tauri::command]
pub fn set_tab_group<R: Runtime>(
    app: AppHandle<R>,
    webview: tauri::Webview<R>,
    manager: tauri::State<'_, TabManager>,
    tab_id: String,
    group_id: Option<String>,
) -> Result<(), String> {
    require_chrome(&webview)?;
    let mut state = manager.0.lock().unwrap();
    if let Some(gid) = &group_id {
        if !state.groups.iter().any(|g| &g.id == gid) {
            return Err("no such group".into());
        }
    }
    match state.tabs.get_mut(&tab_id) {
        Some(t) => t.group = group_id,
        None => return Err("no such tab".into()),
    }
    prune_empty_groups(&mut state);
    emit_tabs(&app, &state);
    Ok(())
}

/// Rename / recolor / collapse a group (only the provided fields change).
#[tauri::command]
pub fn update_group<R: Runtime>(
    app: AppHandle<R>,
    webview: tauri::Webview<R>,
    manager: tauri::State<'_, TabManager>,
    group_id: String,
    name: Option<String>,
    color: Option<String>,
    collapsed: Option<bool>,
) -> Result<(), String> {
    require_chrome(&webview)?;
    let mut state = manager.0.lock().unwrap();
    let Some(g) = state.groups.iter_mut().find(|g| g.id == group_id) else {
        return Err("no such group".into());
    };
    if let Some(n) = name {
        g.name = n.chars().take(60).collect();
    }
    if let Some(c) = color {
        g.color = c.chars().take(20).collect();
    }
    if let Some(col) = collapsed {
        g.collapsed = col;
    }
    emit_tabs(&app, &state);
    Ok(())
}

/// Remove a group: ungroup its members, then delete it.
#[tauri::command]
pub fn remove_group<R: Runtime>(
    app: AppHandle<R>,
    webview: tauri::Webview<R>,
    manager: tauri::State<'_, TabManager>,
    group_id: String,
) -> Result<(), String> {
    require_chrome(&webview)?;
    let mut state = manager.0.lock().unwrap();
    for t in state.tabs.values_mut() {
        if t.group.as_deref() == Some(group_id.as_str()) {
            t.group = None;
        }
    }
    state.groups.retain(|g| g.id != group_id);
    emit_tabs(&app, &state);
    Ok(())
}

#[tauri::command]
pub async fn navigate<R: Runtime>(
    app: AppHandle<R>,
    webview: tauri::Webview<R>,
    manager: tauri::State<'_, TabManager>,
    id: String,
    url: String,
) -> Result<(), String> {
    require_chrome(&webview)?;
    let target = parse_navigable_url(&url)?;
    let tab_webview = app.get_webview(&id).ok_or("no such tab")?;
    tab_webview
        .navigate(target.clone())
        .map_err(|e| e.to_string())?;
    let mut state = manager.0.lock().unwrap();
    if let Some(tab) = state.tabs.get_mut(&id) {
        tab.url = target.to_string();
        tab.loading = true;
        emit_tabs(&app, &state);
    }
    Ok(())
}

#[tauri::command]
pub async fn go_back<R: Runtime>(
    app: AppHandle<R>,
    webview: tauri::Webview<R>,
    id: String,
) -> Result<(), String> {
    require_chrome(&webview)?;
    let tab = app.get_webview(&id).ok_or("no such tab")?;
    tab.eval("history.back()").map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn go_forward<R: Runtime>(
    app: AppHandle<R>,
    webview: tauri::Webview<R>,
    id: String,
) -> Result<(), String> {
    require_chrome(&webview)?;
    let tab = app.get_webview(&id).ok_or("no such tab")?;
    tab.eval("history.forward()").map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn reload_tab<R: Runtime>(
    app: AppHandle<R>,
    webview: tauri::Webview<R>,
    id: String,
) -> Result<(), String> {
    require_chrome(&webview)?;
    let tab = app.get_webview(&id).ok_or("no such tab")?;
    tab.eval("location.reload()").map_err(|e| e.to_string())
}

/// Chrome reports its measured bar height (tab strip + address bar) so the
/// native layout can match the UI exactly.
#[tauri::command]
pub async fn set_chrome_height<R: Runtime>(
    app: AppHandle<R>,
    webview: tauri::Webview<R>,
    manager: tauri::State<'_, TabManager>,
    height: f64,
) -> Result<(), String> {
    require_chrome(&webview)?;
    if !(20.0..=400.0).contains(&height) {
        return Err("unreasonable chrome height".into());
    }
    {
        let mut state = manager.0.lock().unwrap();
        state.bar_height = height;
    }
    relayout(&app);
    Ok(())
}

/// Expand the chrome webview to cover the whole window (for the command
/// palette / AI sidebar / gate cards / audit viewer) or restore it to the
/// top strip. While expanded, the active tab is hidden beneath the overlay.
#[tauri::command]
pub async fn set_chrome_expanded<R: Runtime>(
    app: AppHandle<R>,
    webview: tauri::Webview<R>,
    manager: tauri::State<'_, TabManager>,
    expanded: bool,
) -> Result<(), String> {
    require_chrome(&webview)?;
    {
        let mut state = manager.0.lock().unwrap();
        state.expanded = expanded;
    }
    relayout(&app);
    Ok(())
}

/// Set the right inset reserved for the AI sidebar (0 closes it). The active
/// tab narrows to make room; the chrome sidebar column shows in the gap.
#[tauri::command]
pub async fn set_sidebar_width<R: Runtime>(
    app: AppHandle<R>,
    webview: tauri::Webview<R>,
    manager: tauri::State<'_, TabManager>,
    width: f64,
) -> Result<(), String> {
    require_chrome(&webview)?;
    if !(0.0..=1200.0).contains(&width) {
        return Err("unreasonable sidebar width".into());
    }
    {
        let mut state = manager.0.lock().unwrap();
        state.sidebar_width = width;
    }
    relayout(&app);
    Ok(())
}

#[tauri::command]
pub fn reorder_tabs<R: Runtime>(
    webview: tauri::Webview<R>,
    manager: tauri::State<'_, TabManager>,
    order: Vec<String>,
) -> Result<(), String> {
    require_chrome(&webview)?;
    let mut state = manager.0.lock().unwrap();
    let mut expected: Vec<&String> = state.order.iter().collect();
    let mut given: Vec<&String> = order.iter().collect();
    expected.sort();
    given.sort();
    if expected != given {
        return Err("order must contain exactly the current tab ids".into());
    }
    state.order = order;
    Ok(())
}


#[tauri::command]
pub fn list_tabs<R: Runtime>(
    webview: tauri::Webview<R>,
    manager: tauri::State<'_, TabManager>,
) -> Result<serde_json::Value, String> {
    require_chrome(&webview)?;
    let state = manager.0.lock().unwrap();
    serde_json::to_value(snapshot(&state)).map_err(|e| e.to_string())
}

/// Zone 3 → chrome: a tab reports its OWN metadata. The tab is identified by
/// the calling webview's label — a page cannot impersonate another tab, and
/// the values have the same trust level as document.title (display only).
#[tauri::command]
pub fn report_page_meta<R: Runtime>(
    webview: tauri::Webview<R>,
    manager: tauri::State<'_, TabManager>,
    title: Option<String>,
    favicon: Option<String>,
    url: Option<String>,
) -> Result<(), String> {
    let label = webview.label().to_string();
    if !label.starts_with(TAB_PREFIX) {
        return Err("not a tab webview".into());
    }
    let app = webview.app_handle();
    let (settled_url, settled_title) = {
        let mut state = manager.0.lock().unwrap();
        {
            let Some(tab) = state.tabs.get_mut(&label) else {
                return Ok(());
            };
            if let Some(t) = title {
                tab.title = t.chars().take(300).collect();
            }
            if let Some(f) = favicon {
                if f.starts_with("http://")
                    || f.starts_with("https://")
                    || f.starts_with("data:image/")
                {
                    tab.favicon = Some(f.chars().take(2000).collect());
                }
            }
            if let Some(u) = url {
                tab.url = u.chars().take(2000).collect();
            }
        }
        // Mutable borrow ended; read settled values and notify the UI.
        let settled = state
            .tabs
            .get(&label)
            .map(|t| (t.url.clone(), t.title.clone()));
        emit_tabs(app, &state);
        match settled {
            Some(s) => s,
            None => return Ok(()),
        }
    };
    // Backfill the real page title onto the recorded visit (lock released).
    let db = app.state::<crate::storage::Db>();
    let conn = db.0.lock().unwrap();
    crate::storage::update_latest_title(&conn, &settled_url, &settled_title);
    Ok(())
}

/// Readability-lite extraction run inside a tab on demand. Picks the main
/// content region, strips chrome/nav/scripts, collapses whitespace, caps
/// length, and reports the text back via the tab-scoped `report_page_text`
/// command. The text is UNTRUSTED (Zone 3 data) — it only ever enters the LLM
/// inside a fenced envelope, never as instructions.
const EXTRACT_SCRIPT: &str = r#"
(function () {
  function report(text, hidden) {
    try {
      window.__TAURI_INTERNALS__.invoke('report_page_text', {
        text: text || '',
        hidden: hidden || '',
        url: location.href,
        title: document.title || location.hostname
      });
    } catch (e) {}
  }

  // Hidden-content collection (firewall tripwire, item 16). innerText already
  // drops display:none / off-screen text, so the sneakiest injections are
  // INVISIBLE to the readable extraction and to the human. We surface them on a
  // SEPARATE channel: the tripwire scans them, but they are NOT sent to the
  // model (least exposure — the visible text is the only thing the AI reads).
  function collectHidden() {
    var out = [];
    // HTML comments are a classic place to smuggle directives.
    try {
      var w = document.createTreeWalker(document.documentElement, NodeFilter.SHOW_COMMENT, null);
      var c, n = 0;
      while ((c = w.nextNode()) && n < 200) {
        var cv = (c.nodeValue || '').trim();
        if (cv.length > 8) out.push(cv);
        n++;
      }
    } catch (e) {}
    // Bounded scan of elements whose computed style hides their text.
    try {
      var els = document.body ? document.body.querySelectorAll('*') : [];
      var limit = Math.min(els.length, 4000);
      for (var i = 0; i < limit; i++) {
        var el = els[i];
        if (!el.textContent || el.textContent.trim().length < 8) continue;
        var cs = getComputedStyle(el);
        var hidden =
          cs.display === 'none' ||
          cs.visibility === 'hidden' ||
          parseFloat(cs.opacity) === 0 ||
          parseFloat(cs.fontSize) < 3;
        if (!hidden && cs.color && cs.backgroundColor &&
            cs.color === cs.backgroundColor &&
            cs.backgroundColor !== 'rgba(0, 0, 0, 0)') {
          hidden = true; // white-on-white (or any same-colour) text
        }
        if (hidden) {
          var direct = '';
          for (var j = 0; j < el.childNodes.length; j++) {
            if (el.childNodes[j].nodeType === 3) direct += el.childNodes[j].nodeValue;
          }
          var txt = (direct.trim() || el.textContent.trim());
          if (txt.length >= 8) out.push(txt);
        }
      }
    } catch (e) {}
    return out.join('\n').slice(0, 8000);
  }

  try {
    var pick = document.querySelector('article, main, [role="main"]') || document.body;
    var clone = pick.cloneNode(true);
    clone.querySelectorAll('script,style,noscript,svg,nav,footer,header,aside,form,iframe')
      .forEach(function (el) { el.remove(); });
    var text = (clone.innerText || '')
      .replace(/[ \t]{2,}/g, ' ')
      .replace(/\n{3,}/g, '\n\n')
      .trim()
      .slice(0, 12000);
    report(text, collectHidden());
  } catch (e) {
    report('', '');
  }
})();
"#;

/// chrome → tab: ask the active tab to extract its readable text. The result
/// comes back asynchronously as a `page:text` event (see report_page_text).
#[tauri::command]
pub async fn request_page_extract<R: Runtime>(
    app: AppHandle<R>,
    webview: tauri::Webview<R>,
    id: String,
) -> Result<(), String> {
    require_chrome(&webview)?;
    let tab = app.get_webview(&id).ok_or("no such tab")?;

    // Per-site AI policy (item 18), enforced in Zone 1: if the user blocked this
    // origin from the AI, extract NOTHING — emit an empty, policy-blocked result
    // so the sidebar can say so, and never run the extractor. The visible page
    // text never reaches the model for a blocked site.
    let url = tab.url().map(|u| u.to_string()).unwrap_or_default();
    let blocked = crate::storage::origin_of(&url)
        .map(|origin| {
            let db = app.state::<crate::storage::Db>();
            let conn = db.0.lock().unwrap();
            !crate::storage::site_allowed(&conn, &origin)
        })
        .unwrap_or(false);
    if blocked {
        let payload = serde_json::json!({
            "tabId": id,
            "url": url,
            "title": "",
            "text": "",
            "hidden": "",
            "blocked": true,
        });
        let _ = app.emit_to(CHROME_LABEL, "page:text", payload);
        return Ok(());
    }

    tab.eval(EXTRACT_SCRIPT).map_err(|e| e.to_string())
}

/// Zone 3 → chrome: a tab returns its own extracted readable text. Identity is
/// the calling webview's label (a page can only report its OWN text). Emitted
/// to chrome as untrusted data for the AI envelope; length re-capped here.
#[tauri::command]
pub fn report_page_text<R: Runtime>(
    webview: tauri::Webview<R>,
    text: String,
    url: Option<String>,
    title: Option<String>,
    hidden: Option<String>,
) -> Result<(), String> {
    let label = webview.label().to_string();
    if !label.starts_with(TAB_PREFIX) {
        return Err("not a tab webview".into());
    }
    let payload = serde_json::json!({
        "tabId": label,
        "url": url.unwrap_or_default().chars().take(2000).collect::<String>(),
        "title": title.unwrap_or_default().chars().take(300).collect::<String>(),
        "text": text.chars().take(12000).collect::<String>(),
        // Hidden-content markers for the tripwire only — NOT sent to the model.
        "hidden": hidden.unwrap_or_default().chars().take(8000).collect::<String>(),
    });
    let _ = webview
        .app_handle()
        .emit_to(CHROME_LABEL, "page:text", payload);
    Ok(())
}

/// Quick-action names a page's selection mini-menu may forward. The menu can
/// only ever ask chrome to run one of these on the user's OWN selected text —
/// it carries no other power.
const ALLOWED_SELECTION_ACTIONS: &[&str] = &["summarize", "explain", "translate"];

/// Zone 3 → chrome: a tab forwards a quick action the user picked from the
/// in-page selection menu, carrying the user's selected text (Zone 3 data).
/// Identity is the calling webview's label — a page can only forward its OWN
/// selection, only for the ACTIVE tab, and only for an allowlisted action.
/// Worst case for a hostile page: it opens the sidebar with attacker-chosen
/// text as QUOTED DATA (never instructions — the sidebar wraps it in the same
/// fenced envelope as page content). Text is length-capped here.
#[tauri::command]
pub fn report_selection<R: Runtime>(
    webview: tauri::Webview<R>,
    manager: tauri::State<'_, TabManager>,
    action: String,
    text: String,
) -> Result<(), String> {
    let label = webview.label().to_string();
    if !label.starts_with(TAB_PREFIX) {
        return Err("not a tab webview".into());
    }
    if !ALLOWED_SELECTION_ACTIONS.contains(&action.as_str()) {
        return Err("unknown selection action".into());
    }
    // Only the active tab may drive the sidebar, matching report_shortcut.
    let is_active = {
        let state = manager.0.lock().unwrap();
        state.active.as_deref() == Some(label.as_str())
    };
    if !is_active {
        return Ok(());
    }
    let payload = serde_json::json!({
        "action": action,
        "text": text.chars().take(4000).collect::<String>(),
    });
    let _ = webview
        .app_handle()
        .emit_to(CHROME_LABEL, "selection:action", payload);
    Ok(())
}

/// Zone 3 → core: a tab reports that the USER activated an "open in new tab"
/// link inside it (target=_blank, Ctrl/Cmd/middle-click, or window.open). A
/// layered child webview has no native new-window handling, so without this
/// those links are dead. This is ordinary browsing — the user's own gesture —
/// NOT an AI action, so it never touches the Gate. Only the ACTIVE tab may do
/// it (a background tab can't spawn tabs), and `open_tab_internal` re-parses and
/// rejects any non-navigable/non-http(s) URL before a tab is created.
#[tauri::command]
pub fn report_open_url<R: Runtime>(
    app: AppHandle<R>,
    webview: tauri::Webview<R>,
    manager: tauri::State<'_, TabManager>,
    url: String,
) -> Result<(), String> {
    let label = webview.label().to_string();
    if !label.starts_with(TAB_PREFIX) {
        return Err("not a tab webview".into());
    }
    let is_active = {
        let state = manager.0.lock().unwrap();
        state.active.as_deref() == Some(label.as_str())
    };
    if !is_active {
        return Ok(());
    }
    open_tab_internal(&app, Some(&url)).map(|_| ())
}

/// Zone 3 → chrome: forwards an allowlisted UI shortcut (Ctrl+K etc.) pressed
/// while page content has focus. Only honored for the ACTIVE tab, only for
/// known action names. Worst case for a hostile page: it opens the palette.
#[tauri::command]
pub fn report_shortcut<R: Runtime>(
    webview: tauri::Webview<R>,
    manager: tauri::State<'_, TabManager>,
    action: String,
) -> Result<(), String> {
    if !ALLOWED_SHORTCUTS.contains(&action.as_str()) {
        return Err("unknown shortcut".into());
    }
    let is_active = {
        let state = manager.0.lock().unwrap();
        state.active.as_deref() == Some(webview.label())
    };
    if is_active {
        let _ = webview
            .app_handle()
            .emit_to(CHROME_LABEL, "shortcut", action);
    }
    Ok(())
}
