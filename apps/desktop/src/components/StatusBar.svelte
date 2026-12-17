<script lang="ts">
  // Barra de estado: sincronización real de cada cuenta y el aviso de privacidad.
  import { app } from '../lib/app.svelte';
  import type { SyncStatus } from '../lib/api';
  import { accountColor, ago } from '../lib/format';
  import Icon from './Icon.svelte';

  let now = $state(Date.now());
  $effect(() => {
    const iv = setInterval(() => (now = Date.now()), 30_000);
    return () => clearInterval(iv);
  });

  function text(s: SyncStatus | undefined): string {
    if (!s) return 'Sin sincronizar todavía';
    if (s.state === 'syncing') return s.message ?? app.progressText(s.accountId) ?? 'Sincronizando…';
    if (s.state === 'offline') return s.message ?? 'Sin conexión';
    if (s.state === 'error') return s.message ?? 'Error al sincronizar';
    return `Al día, ${ago(s.lastSync, now)}`;
  }
  const icon = (s: SyncStatus | undefined) => (s?.state === 'offline' ? 'wifioff' : s?.state === 'error' ? 'alert' : s?.state === 'idle' ? 'check' : 'sync');
</script>

<footer class="status">
  <ul aria-label="Estado de la sincronización">
    {#each app.accounts as a, i (a.id)}
      {@const s = app.status[a.id]}
      <li class={s?.state ?? 'none'} title={`${a.email}: ${text(s)}`}>
        <i class="acc-dot" style:--dot={accountColor(i)}></i>
        <Icon name={icon(s)} size={13} spin={s?.state === 'syncing'} />
        <span class="who">{a.email}</span>
        <span role="status">{text(s)}</span>
      </li>
    {/each}
  </ul>
  <span class="sp"></span>
  <span class="priv" title="Cuelebre no tiene servidores propios: habla solo con tu proveedor de correo.">
    <Icon name="shield" size={13} /><span>Tu correo se guarda en este equipo; Cuelebre no tiene servidores propios</span>
  </span>
</footer>

<style>
  .status {
    position: relative;
    z-index: 1;
    display: flex;
    align-items: center;
    gap: 14px;
    height: var(--status);
    padding: 0 14px;
    font-size: 11.5px;
    color: var(--ink2);
    white-space: nowrap;
    min-width: 0;
  }
  ul {
    list-style: none;
    display: flex;
    gap: 18px;
    margin: 0;
    padding: 0;
    min-width: 0;
  }
  li {
    display: flex;
    gap: 5px;
    align-items: center;
    min-width: 0;
  }
  .who {
    font-weight: 600;
  }
  li.error {
    color: var(--bad);
  }
  li.offline {
    color: var(--gold);
  }
  .sp {
    flex: 1;
  }
  .priv {
    display: flex;
    gap: 5px;
    align-items: center;
    min-width: 0;
    overflow: hidden;
  }
  .priv span {
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .priv :global(svg) {
    color: var(--ok);
  }
  @media (max-width: 1279px) {
    .who {
      display: none;
    }
  }
</style>
