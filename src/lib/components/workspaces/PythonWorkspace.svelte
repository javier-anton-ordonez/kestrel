<script lang="ts">
  // Python workspace. Interim body: the serverless script runner, which the
  // Python workspace (KES-18) turns into the editor + explorer workspace.
  import PythonPanel from "../python/PythonPanel.svelte";
  import type { WorkspaceProps } from "../../workspaces.svelte";

  let { connection, entry }: WorkspaceProps = $props();
</script>

<section class="workspace" aria-label={`${entry.label} · ${connection.name}`}>
  <PythonPanel />
</section>

<style>
  .workspace {
    display: flex;
    flex-direction: column;
    flex: 1;
    min-height: 0;
  }
</style>
