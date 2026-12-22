<script lang="ts">
  import { formatCount } from "./format";
  import { byProgram, endpoint, matches, stateLabel, type Connections } from "./network";

  // Which programs hold which connections (ADR-076): one line per program,
  // opened for its connections. Read by the page; nothing is looked up
  // about the addresses.

  interface Props {
    data: Connections | null;
    error: string | null;
  }

  let { data, error }: Props = $props();

  let search = $state("");
  let show = $state<"active" | "listening" | "all">("active");

  const all = $derived(data?.connections ?? []);
  const active = $derived(all.filter((c) => c.remoteIp !== null));
  const waiting = $derived(all.filter((c) => c.remoteIp === null));
  const found = $derived((show === "all" ? all : show === "active" ? active : waiting).filter((c) => matches(c, search.trim())));
  const groups = $derived(byProgram(found));
</script>

<section class="card" aria-labelledby="network-connections" data-network-connections>
  <h2 id="network-connections" class="section-title">Connections</h2>
  {#if error !== null}
    <p class="callout danger" role="alert">{error}</p>
  {/if}
  {#if data === null}
    {#if error === null}
      <p class="muted small-text">Loading…</p>
    {/if}
  {:else if data.unavailable !== null}
    <p class="callout neutral small-text">Not available here: {data.unavailable}.</p>
  {:else}
    <div class="filters">
      <select aria-label="Which connections" value={show} onchange={(e) => (show = (e.currentTarget as HTMLSelectElement).value as typeof show)}>
        <option value="active">Active ({formatCount(active.length)})</option>
        <option value="listening">Listening and open ({formatCount(waiting.length)})</option>
        <option value="all">All ({formatCount(all.length)})</option>
      </select>
      <input type="search" placeholder="Program, address, port or state" aria-label="Search connections" bind:value={search} />
    </div>
    {#if data.total > all.length}
      <p class="muted small-text">Showing {formatCount(all.length)} of {formatCount(data.total)}, those in use first.</p>
    {/if}
    {#if groups.length === 0}
      <p class="muted small-text">No connection matches.</p>
    {/if}
    {#each groups as g (g.program)}
      <details data-program={g.program ?? ""}>
        <summary>
          <span class="program">{g.program ?? "Unknown program"}</span>
          <span class="muted small-text"
            >{formatCount(g.connections.length)} {g.connections.length === 1 ? "connection" : "connections"}{#if g.remotes > 0}
              {" "}to {formatCount(g.remotes)} {g.remotes === 1 ? "address" : "addresses"}{/if}</span
          >
        </summary>
        <div class="scroll">
          <table>
            <thead><tr><th>Protocol</th><th>Local</th><th>Remote</th><th>State</th><th class="num">Process</th></tr></thead>
            <tbody>
              {#each g.connections as c, i (i)}
                <tr>
                  <td>{c.protocol.toUpperCase()}</td>
                  <td class="mono">{endpoint(c.localIp, c.localPort)}</td>
                  <td class="mono">{c.remoteIp === null ? "–" : endpoint(c.remoteIp, c.remotePort ?? 0)}</td>
                  <td>{stateLabel(c.state)}</td>
                  <td class="num">{c.pid ?? "–"}</td>
                </tr>
              {/each}
            </tbody>
          </table>
        </div>
      </details>
    {/each}
    {#if groups.some((g) => g.program === null)}
      <p class="muted small-text">The system tells sotyware only which of your own programs hold a connection; other users' and closed ones are unknown.</p>
    {/if}
  {/if}
</section>

<style>
  .filters {
    display: flex;
    flex-wrap: wrap;
    gap: var(--space-2);
    margin-bottom: var(--space-3);
  }

  .filters input {
    flex: 1 1 14rem;
  }

  details {
    border-top: 1px solid var(--border);
    padding: var(--space-2) 0;
  }

  summary {
    cursor: pointer;
  }

  .program {
    font-weight: var(--weight-medium);
    margin-right: var(--space-2);
    overflow-wrap: anywhere;
  }

  .scroll {
    overflow-x: auto;
    margin-top: var(--space-2);
  }

  td,
  th {
    white-space: nowrap;
  }

  .num {
    text-align: right;
    font-variant-numeric: tabular-nums;
  }
</style>
