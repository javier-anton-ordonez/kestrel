<script lang="ts">
  import { LINE_ICONS, type LineIconName } from "../icons";

  let {
    name,
    size = 15,
  }: {
    name: LineIconName;
    size?: number;
  } = $props();
</script>

<svg
  width={size}
  height={size}
  viewBox="0 0 24 24"
  fill="none"
  stroke="currentColor"
  stroke-width="1.5"
  stroke-linecap="round"
  stroke-linejoin="round"
  aria-hidden="true"
>
  {#each LINE_ICONS[name] as d}
    <path {d} />
  {/each}
</svg>
