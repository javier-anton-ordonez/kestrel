<script lang="ts">
  // Data workspace. Interim body: the schema explorer, which the Data
  // workspace redesign (KES-23) replaces.
  import SchemaViewer from "../SchemaViewer.svelte";
  import type { WorkspaceProps } from "../../workspaces.svelte";

  let { connection, entry }: WorkspaceProps = $props();
</script>

<section class="workspace" aria-label={`${entry.label} · ${connection.name}`}>
  <SchemaViewer {connection} />
</section>

<style>
  .workspace {
    display: flex;
    flex-direction: column;
    flex: 1;
    min-height: 0;
  }
</style>
