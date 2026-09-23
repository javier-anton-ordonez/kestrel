<script lang="ts">
  interface NavSection {
    title: string;
    message: string;
    hint?: string;
  }

  const sections: NavSection[] = [
    {
      title: "Connections",
      message: "No connections yet",
      hint: "Add a database connection to get started",
    },
    {
      title: "Schema",
      message: "No database selected",
    },
  ];
</script>

<div class="app">
  <aside class="sidebar">
    <header class="sidebar-header">
      <span class="logo" aria-hidden="true">🦅</span>
      <h1 class="brand">Kestrel</h1>
    </header>

    <nav class="sidebar-nav">
      {#each sections as section (section.title)}
        <section class="nav-section">
          <h2 class="nav-title">{section.title}</h2>
          <div class="empty-state">
            <p class="empty-message">{section.message}</p>
            {#if section.hint}
              <p class="empty-hint">{section.hint}</p>
            {/if}
          </div>
        </section>
      {/each}
    </nav>

    <footer class="sidebar-footer">
      <span>v0.1.0</span>
    </footer>
  </aside>

  <main class="main-area">
    <div class="empty-state main-empty">
      <h2>Welcome to Kestrel</h2>
      <p>
        Connect to a SQLite, MySQL, MariaDB or Redis database to start
        exploring your data.
      </p>
    </div>
  </main>
</div>