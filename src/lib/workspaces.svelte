<!--
  Workspace registry — the single list of actions the shell offers and what
  each one mounts. The rail and the workspace area read this list; neither
  enumerates actions, so a new action is an entry added here.

  It is a `.svelte` file (module script, no markup) because entries reference
  workspace components, and `tsc` cannot resolve a `.svelte` import from a
  plain `.ts` module: `npm run check:ts` would fail on every entry.
-->
<script module lang="ts">
  import type { Component } from "svelte";
  import type { LineIconName } from "./icons";
  import type { ConnectionEntry } from "./types";
  import DataWorkspace from "./components/workspaces/DataWorkspace.svelte";
  import PlaceholderWorkspace from "./components/workspaces/PlaceholderWorkspace.svelte";
  import QueryWorkspace from "./components/workspaces/QueryWorkspace.svelte";
  import PythonWorkspace from "./components/workspaces/PythonWorkspace.svelte";

  /** Props every workspace component gets from the shell's single mount point. */
  export interface WorkspaceProps {
    connection: ConnectionEntry;
    /** The entry being mounted; placeholders read their copy from it. */
    entry: WorkspaceDefinition;
  }

  export interface WorkspaceDefinition {
    id: string;
    label: string;
    icon: LineIconName;
    component: Component<WorkspaceProps>;
    /** One line on what the workspace does once it is not a placeholder. */
    summary?: string;
    /**
     * Ticket that ships the real workspace. Entries declare it explicitly,
     * `undefined` when the workspace is already shipped: `as const` keeps each
     * entry's own shape, and a field an entry omits is not readable on the
     * union consumers iterate.
     */
    plannedIn?: string;
  }

  export const WORKSPACES = [
    {
      id: "data",
      label: "Data",
      icon: "table",
      component: DataWorkspace,
      summary: "Browse tables and rows of the active connection.",
      plannedIn: undefined,
    },
    {
      id: "sql",
      label: "SQL",
      icon: "code",
      component: QueryWorkspace,
      summary: "Saved queries per connection; the editor lands with KES-7.",
      plannedIn: "KES-7",
    },
    {
      id: "python",
      label: "Python",
      icon: "terminal",
      component: PythonWorkspace,
      summary: "Write and run Python scripts against your connections.",
      plannedIn: undefined,
    },
    {
      id: "redis",
      label: "Redis",
      icon: "drum",
      component: PlaceholderWorkspace,
      summary: "Key browser: keyspace scan, value types and TTL.",
      plannedIn: "KES-11",
    },
  ] as const satisfies readonly WorkspaceDefinition[];

  export type WorkspaceId = (typeof WORKSPACES)[number]["id"];

  /** Action shown when a connection is opened. */
  export const DEFAULT_WORKSPACE_ID: WorkspaceId = WORKSPACES[0].id;
</script>
