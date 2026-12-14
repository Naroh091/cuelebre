<script lang="ts">
  import { ICONS, type IconName } from '../lib/icons';

  let { name, size = 16, spin = false, filled = false }: { name: IconName | string; size?: number; spin?: boolean; filled?: boolean } = $props();
  const d = $derived(ICONS[name as IconName] ?? ICONS.folder);
</script>

<svg class:spin viewBox="0 0 24 24" width={size} height={size} fill={filled ? 'currentColor' : 'none'} aria-hidden="true" focusable="false">
  <path {d} />
</svg>

<style>
  svg {
    flex: none;
    display: block;
    stroke: currentColor;
    stroke-width: 1.7;
    stroke-linecap: round;
    stroke-linejoin: round;
  }
</style>
