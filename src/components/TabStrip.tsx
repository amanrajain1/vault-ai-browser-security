import { useEffect, useRef, useState } from "react";
import {
  activateTab,
  closeTab,
  createGroup,
  createTab,
  removeGroup,
  reorderTabs,
  setTabGroup,
  tabsStore,
  updateGroup,
} from "../lib/browser";
import { useStore } from "../lib/store";
import type { TabGroup, TabInfo } from "../lib/types";

/** Group colour ids → hex. Inline styles (not dynamic Tailwind classes, which
 * the purge would drop). */
const GROUP_COLORS: Record<string, string> = {
  teal: "#4fd1c5",
  blue: "#60a5fa",
  purple: "#a78bfa",
  pink: "#f472b6",
  red: "#f87171",
  orange: "#fb923c",
  yellow: "#fbbf24",
  green: "#34d399",
};
const COLOR_IDS = Object.keys(GROUP_COLORS);
const colorOf = (c: string) => GROUP_COLORS[c] ?? GROUP_COLORS.teal;

type Menu =
  | { kind: "tab"; id: string; x: number; y: number }
  | { kind: "group"; id: string; x: number; y: number }
  | null;

function TabIcon({ tab }: { tab: TabInfo }) {
  const [ok, setOk] = useState(true);
  if (tab.loading)
    return (
      <span className="size-3.5 shrink-0 animate-spin rounded-full border border-border border-t-accent" />
    );
  if (tab.favicon && ok)
    return (
      <img
        src={tab.favicon}
        alt=""
        onError={() => setOk(false)}
        className="size-3.5 shrink-0 rounded-sm"
      />
    );
  return (
    <span className="flex size-3.5 shrink-0 items-center justify-center rounded-sm bg-border text-[9px] text-text-dim">
      {(tab.title[0] ?? "?").toUpperCase()}
    </span>
  );
}

function Tab({
  tab,
  active,
  accent,
  onMenu,
}: {
  tab: TabInfo;
  active: boolean;
  accent?: string;
  onMenu: (e: React.MouseEvent) => void;
}) {
  return (
    <div
      data-tab-id={tab.id}
      draggable
      onClick={() => void activateTab(tab.id)}
      onContextMenu={onMenu}
      onAuxClick={(e) => {
        if (e.button === 1) void closeTab(tab.id);
      }}
      style={accent ? { boxShadow: `inset 2px 0 0 ${accent}` } : undefined}
      className={`group flex h-8 min-w-0 max-w-52 flex-1 cursor-default items-center gap-2 rounded-md px-2.5 text-xs transition-colors duration-100 ${
        active
          ? "bg-surface-2 text-text"
          : "text-text-dim hover:bg-surface hover:text-text"
      }`}
      title={tab.url}
    >
      <TabIcon tab={tab} />
      <span className="min-w-0 flex-1 truncate">{tab.title || "New tab"}</span>
      <button
        onClick={(e) => {
          e.stopPropagation();
          void closeTab(tab.id);
        }}
        className="hidden size-4 shrink-0 items-center justify-center rounded text-text-dim hover:bg-border hover:text-text group-hover:flex"
        aria-label="Close tab"
      >
        ×
      </button>
    </div>
  );
}

function GroupBlock({
  group,
  members,
  active,
  onMenu,
  onTabMenu,
}: {
  group: TabGroup;
  members: TabInfo[];
  active: string | null;
  onMenu: (e: React.MouseEvent) => void;
  onTabMenu: (id: string, e: React.MouseEvent) => void;
}) {
  const color = colorOf(group.color);
  const hasActive = members.some((m) => m.id === active);
  return (
    <div
      className="flex h-8 items-center gap-1 rounded-md px-1"
      style={{ background: `${color}1a` }}
    >
      <button
        onClick={() => void updateGroup(group.id, { collapsed: !group.collapsed })}
        onContextMenu={onMenu}
        title={group.name}
        className="flex h-6 items-center gap-1.5 rounded px-1.5 text-xs font-medium"
        style={{ color }}
      >
        <span
          className="size-2.5 shrink-0 rounded-full"
          style={{ background: color }}
        />
        <span className="max-w-28 truncate">{group.name}</span>
        {group.collapsed && (
          <span className="rounded-full bg-black/25 px-1.5 text-[10px]">
            {members.length}
          </span>
        )}
      </button>
      {!group.collapsed &&
        members.map((m) => (
          <Tab
            key={m.id}
            tab={m}
            active={m.id === active}
            accent={color}
            onMenu={(e) => onTabMenu(m.id, e)}
          />
        ))}
      {group.collapsed && hasActive && (
        <span
          className="mr-1 size-1.5 rounded-full"
          style={{ background: color }}
          title="Active tab is in this collapsed group"
        />
      )}
    </div>
  );
}

export default function TabStrip() {
  const { tabs, groups, active } = useStore(tabsStore);
  const dragId = useRef<string | null>(null);
  const [menu, setMenu] = useState<Menu>(null);
  const [renaming, setRenaming] = useState<string | null>(null);

  useEffect(() => {
    if (!menu) return;
    const close = () => setMenu(null);
    window.addEventListener("click", close);
    window.addEventListener("blur", close);
    return () => {
      window.removeEventListener("click", close);
      window.removeEventListener("blur", close);
    };
  }, [menu]);

  const handleDragOver = (e: React.DragEvent) => {
    e.preventDefault();
    const over = (e.target as HTMLElement).closest<HTMLElement>("[data-tab-id]");
    const from = dragId.current;
    if (!over || !from || over.dataset.tabId === from) return;
    const order = tabs.map((t) => t.id);
    const fromIdx = order.indexOf(from);
    const toIdx = order.indexOf(over.dataset.tabId!);
    if (fromIdx < 0 || toIdx < 0) return;
    order.splice(toIdx, 0, ...order.splice(fromIdx, 1));
    tabsStore.set({ tabs: order.map((id) => tabs.find((t) => t.id === id)!) });
    void reorderTabs(order);
  };

  // Build the render list: walk tabs in order; the first time a grouped tab is
  // seen, emit its whole group block (all its members, in order); ungrouped tabs
  // render inline. This keeps groups visually contiguous without reordering.
  const groupById = new Map(groups.map((g) => [g.id, g]));
  const rendered = new Set<string>();
  const items: React.ReactNode[] = [];
  const openTabMenu = (id: string, e: React.MouseEvent) => {
    e.preventDefault();
    e.stopPropagation();
    setMenu({ kind: "tab", id, x: e.clientX, y: e.clientY });
  };
  for (const tab of tabs) {
    const gid = tab.group ?? null;
    if (gid && groupById.has(gid)) {
      if (rendered.has(gid)) continue;
      rendered.add(gid);
      const group = groupById.get(gid)!;
      const members = tabs.filter((t) => t.group === gid);
      items.push(
        <GroupBlock
          key={gid}
          group={group}
          members={members}
          active={active}
          onMenu={(e) => {
            e.preventDefault();
            e.stopPropagation();
            setMenu({ kind: "group", id: gid, x: e.clientX, y: e.clientY });
          }}
          onTabMenu={openTabMenu}
        />,
      );
    } else {
      items.push(
        <Tab
          key={tab.id}
          tab={tab}
          active={tab.id === active}
          onMenu={(e) => openTabMenu(tab.id, e)}
        />,
      );
    }
  }

  return (
    <div
      className="flex h-10 items-center gap-1 border-b border-border bg-bg px-2"
      onDragStart={(e) => {
        const el = (e.target as HTMLElement).closest<HTMLElement>("[data-tab-id]");
        dragId.current = el?.dataset.tabId ?? null;
      }}
      onDragOver={handleDragOver}
      onDragEnd={() => (dragId.current = null)}
    >
      {items}
      <button
        onClick={() => void createTab()}
        className="flex size-7 shrink-0 items-center justify-center rounded-md text-text-dim hover:bg-surface hover:text-text"
        aria-label="New tab (Ctrl+T)"
        title="New tab (Ctrl+T)"
      >
        +
      </button>

      {menu && (
        <ContextMenu
          menu={menu}
          groups={groups}
          tabs={tabs}
          onRenameStart={(id) => {
            setRenaming(id);
            setMenu(null);
          }}
        />
      )}
      {renaming && (
        <RenameDialog
          group={groups.find((g) => g.id === renaming)}
          onDone={() => setRenaming(null)}
        />
      )}
    </div>
  );
}

function ContextMenu({
  menu,
  groups,
  tabs,
  onRenameStart,
}: {
  menu: NonNullable<Menu>;
  groups: TabGroup[];
  tabs: TabInfo[];
  onRenameStart: (id: string) => void;
}) {
  const style: React.CSSProperties = {
    left: Math.min(menu.x, window.innerWidth - 200),
    top: menu.y,
  };
  const Item = ({
    label,
    onClick,
    danger,
  }: {
    label: string;
    onClick: () => void;
    danger?: boolean;
  }) => (
    <button
      onClick={onClick}
      className={`block w-full px-3 py-1.5 text-left text-xs hover:bg-surface-2 ${
        danger ? "text-danger" : "text-text"
      }`}
    >
      {label}
    </button>
  );

  return (
    <div
      style={style}
      onClick={(e) => e.stopPropagation()}
      className="fixed z-50 w-48 overflow-hidden rounded-md border border-border bg-surface py-1 shadow-xl"
    >
      {menu.kind === "tab" ? (
        <TabMenu id={menu.id} groups={groups} tabs={tabs} Item={Item} />
      ) : (
        <GroupMenu id={menu.id} groups={groups} Item={Item} onRenameStart={onRenameStart} />
      )}
    </div>
  );
}

function TabMenu({
  id,
  groups,
  tabs,
  Item,
}: {
  id: string;
  groups: TabGroup[];
  tabs: TabInfo[];
  Item: (p: { label: string; onClick: () => void; danger?: boolean }) => React.JSX.Element;
}) {
  const tab = tabs.find((t) => t.id === id);
  const others = groups.filter((g) => g.id !== tab?.group);
  return (
    <>
      <Item label="New group from tab" onClick={() => void createGroup(id)} />
      {others.map((g) => (
        <Item
          key={g.id}
          label={`Move to ${g.name}`}
          onClick={() => void setTabGroup(id, g.id)}
        />
      ))}
      {tab?.group && (
        <Item label="Remove from group" onClick={() => void setTabGroup(id, null)} />
      )}
      <div className="my-1 border-t border-border" />
      <Item label="Close tab" onClick={() => void closeTab(id)} danger />
    </>
  );
}

function GroupMenu({
  id,
  groups,
  Item,
  onRenameStart,
}: {
  id: string;
  groups: TabGroup[];
  Item: (p: { label: string; onClick: () => void; danger?: boolean }) => React.JSX.Element;
  onRenameStart: (id: string) => void;
}) {
  const group = groups.find((g) => g.id === id);
  if (!group) return null;
  return (
    <>
      <Item label="Rename group" onClick={() => onRenameStart(id)} />
      <div className="flex gap-1.5 px-3 py-2">
        {COLOR_IDS.map((c) => (
          <button
            key={c}
            aria-label={c}
            onClick={() => void updateGroup(id, { color: c })}
            className="size-4 rounded-full ring-offset-1 ring-offset-surface hover:ring-2"
            style={{
              background: colorOf(c),
              boxShadow: group.color === c ? `0 0 0 2px ${colorOf(c)}` : undefined,
            }}
          />
        ))}
      </div>
      <Item
        label={group.collapsed ? "Expand group" : "Collapse group"}
        onClick={() => void updateGroup(id, { collapsed: !group.collapsed })}
      />
      <div className="my-1 border-t border-border" />
      <Item label="Ungroup" onClick={() => void removeGroup(id)} danger />
    </>
  );
}

function RenameDialog({
  group,
  onDone,
}: {
  group: TabGroup | undefined;
  onDone: () => void;
}) {
  const [value, setValue] = useState(group?.name ?? "");
  const ref = useRef<HTMLInputElement>(null);
  useEffect(() => ref.current?.select(), []);
  if (!group) return null;
  const commit = () => {
    const name = value.trim();
    if (name) void updateGroup(group.id, { name });
    onDone();
  };
  return (
    <div
      className="fixed inset-0 z-50 flex items-start justify-center bg-black/40 pt-24"
      onClick={onDone}
    >
      <div
        className="w-72 rounded-lg border border-border bg-surface p-4 shadow-2xl"
        onClick={(e) => e.stopPropagation()}
      >
        <div className="mb-2 text-xs text-text-dim">Rename group</div>
        <input
          ref={ref}
          value={value}
          onChange={(e) => setValue(e.target.value)}
          onKeyDown={(e) => {
            if (e.key === "Enter") commit();
            if (e.key === "Escape") onDone();
          }}
          className="h-9 w-full rounded-md border border-border bg-bg px-3 text-sm text-text outline-none focus:border-accent"
        />
        <div className="mt-3 flex justify-end gap-2">
          <button
            onClick={onDone}
            className="rounded-md px-3 py-1.5 text-sm text-text-dim hover:text-text"
          >
            Cancel
          </button>
          <button
            onClick={commit}
            className="rounded-md bg-accent px-3 py-1.5 text-sm font-semibold text-[#06110f]"
          >
            Save
          </button>
        </div>
      </div>
    </div>
  );
}
