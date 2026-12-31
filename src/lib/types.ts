export interface TabInfo {
  id: string;
  url: string;
  title: string;
  favicon: string | null;
  loading: boolean;
  /** Id of the group this tab belongs to, if any. */
  group?: string | null;
}

export interface TabGroup {
  id: string;
  name: string;
  /** Colour id (teal/blue/purple/…) mapped to a palette in the tab strip. */
  color: string;
  collapsed: boolean;
}

export interface TabsSnapshot {
  tabs: TabInfo[];
  groups: TabGroup[];
  active: string | null;
}
