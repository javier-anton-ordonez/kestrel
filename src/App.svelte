<script lang="ts">
  interface NavSection {
    id: string;
    title: string;
    message: string;
    hint: string;
    icon: "connection" | "query";
  }

  const sections: NavSection[] = [
    {
      id: "connections",
      title: "Connections",
      message: "No connections yet",
      hint: "Add a database connection to get started",
      icon: "connection",
    },
    {
      id: "queries",
      title: "Saved Queries",
      message: "No saved queries",
      hint: "Save a query to run it later",
      icon: "query",
    },
  ];

  const engines = ["sqlite", "mysql", "mariadb", "redis"];

  const version = "v0.1.0";
</script>

<div class="app">
  <!-- ============ Sidebar ============ -->
  <aside class="sidebar">
    <header class="sidebar-header">
      <div class="sidebar-brand">
        <!-- Logo mark: gradient tile + "K" glyph (no external assets) -->
        <svg
          class="logo-mark"
          width="26"
          height="26"
          viewBox="0 0 28 28"
          aria-hidden="true"
        >
          <defs>
            <linearGradient id="kestrelLogo" x1="0" y1="0" x2="1" y2="1">
              <stop offset="0%" stop-color="#4c7dff" />
              <stop offset="100%" stop-color="#8b5cf6" />
            </linearGradient>
          </defs>
          <rect x="1" y="1" width="26" height="26" rx="7" fill="url(#kestrelLogo)" />
          <path
            d="M9.5 7v14M9.5 14l8.5-7M9.5 14l8.5 7"
            fill="none"
            stroke="#ffffff"
            stroke-width="2.6"
            stroke-linecap="round"
            stroke-linejoin="round"
          />
        </svg>
        <h1 class="brand">Kestrel</h1>
      </div>

      <button class="btn btn-primary btn-full" type="button">
        <svg
          width="14"
          height="14"
          viewBox="0 0 24 24"
          fill="none"
          stroke="currentColor"
          stroke-width="2.4"
          stroke-linecap="round"
          aria-hidden="true"
        >
          <path d="M12 5v14M5 12h14" />
        </svg>
        New Connection
      </button>
    </header>

    <nav class="sidebar-nav">
      {#each sections as section (section.id)}
        <section class="nav-section">
          <h2 class="nav-label">{section.title}</h2>
          <div class="nav-card">
            <span class="nav-card-icon">
              {#if section.icon === "connection"}
                <!-- plug: database connection -->
                <svg
                  width="17"
                  height="17"
                  viewBox="0 0 24 24"
                  fill="none"
                  stroke="currentColor"
                  stroke-width="1.8"
                  stroke-linecap="round"
                  stroke-linejoin="round"
                  aria-hidden="true"
                >
                  <path d="M12 22v-5" />
                  <path d="M9 8V2" />
                  <path d="M15 8V2" />
                  <path d="M18 8v5a4 4 0 0 1-4 4h-4a4 4 0 0 1-4-4V8Z" />
                </svg>
              {:else}
                <!-- code brackets: query -->
                <svg
                  width="17"
                  height="17"
                  viewBox="0 0 24 24"
                  fill="none"
                  stroke="currentColor"
                  stroke-width="1.8"
                  stroke-linecap="round"
                  stroke-linejoin="round"
                  aria-hidden="true"
                >
                  <polyline points="16 18 22 12 16 6" />
                  <polyline points="8 6 2 12 8 18" />
                </svg>
              {/if}
            </span>
            <p class="nav-card-message">{section.message}</p>
            <p class="nav-card-hint">{section.hint}</p>
          </div>
        </section>
      {/each}
    </nav>

    <footer class="sidebar-footer">
      <span class="version">{version}</span>
      <button class="icon-btn" type="button" aria-label="Settings" title="Settings">
        <!-- gear -->
        <svg
          width="15"
          height="15"
          viewBox="0 0 24 24"
          fill="none"
          stroke="currentColor"
          stroke-width="1.7"
          stroke-linecap="round"
          stroke-linejoin="round"
          aria-hidden="true"
        >
          <circle cx="12" cy="12" r="3" />
          <path
            d="M19.4 15a1.65 1.65 0 0 0 .33 1.82l.06.06a2 2 0 0 1 0 2.83 2 2 0 0 1-2.83 0l-.06-.06a1.65 1.65 0 0 0-1.82-.33 1.65 1.65 0 0 0-1 1.51V21a2 2 0 0 1-2 2 2 2 0 0 1-2-2v-.09A1.65 1.65 0 0 0 9 19.4a1.65 1.65 0 0 0-1.82.33l-.06.06a2 2 0 0 1-2.83 0 2 2 0 0 1 0-2.83l.06-.06a1.65 1.65 0 0 0 .33-1.82 1.65 1.65 0 0 0-1.51-1H3a2 2 0 0 1-2-2 2 2 0 0 1 2-2h.09A1.65 1.65 0 0 0 4.6 9a1.65 1.65 0 0 0-.33-1.82l-.06-.06a2 2 0 0 1 0-2.83 2 2 0 0 1 2.83 0l.06.06a1.65 1.65 0 0 0 1.82.33H9a1.65 1.65 0 0 0 1-1.51V3a2 2 0 0 1 2-2 2 2 0 0 1 2 2v.09a1.65 1.65 0 0 0 1 1.51 1.65 1.65 0 0 0 1.82-.33l.06-.06a2 2 0 0 1 2.83 0 2 2 0 0 1 0 2.83l-.06.06a1.65 1.65 0 0 0-.33 1.82V9a1.65 1.65 0 0 0 1.51 1H21a2 2 0 0 1 2 2 2 2 0 0 1-2 2h-.09a1.65 1.65 0 0 0-1.51 1z"
          />
        </svg>
      </button>
    </footer>
  </aside>

  <!-- ============ Main area ============ -->
  <main class="main-area">
    <!-- Tab strip (placeholder for real tabs) -->
    <div class="tab-strip" role="tablist" aria-label="Open views">
      <button class="tab tab-active" type="button" role="tab" aria-selected="true">
        <span class="tab-dot" aria-hidden="true"></span>
        Welcome
      </button>
      <button class="tab tab-new" type="button" aria-label="New tab" title="New tab">
        <svg
          width="14"
          height="14"
          viewBox="0 0 24 24"
          fill="none"
          stroke="currentColor"
          stroke-width="2.2"
          stroke-linecap="round"
          aria-hidden="true"
        >
          <path d="M12 5v14M5 12h14" />
        </svg>
      </button>
    </div>

    <!-- Welcome state -->
    <div class="welcome">
      <div class="welcome-icon">
        <!-- database cylinder glyph -->
        <svg
          width="38"
          height="38"
          viewBox="0 0 24 24"
          fill="none"
          stroke="currentColor"
          stroke-width="1.7"
          stroke-linecap="round"
          stroke-linejoin="round"
          aria-hidden="true"
        >
          <ellipse cx="12" cy="5.5" rx="7.5" ry="2.8" />
          <path d="M4.5 5.5v13c0 1.55 3.36 2.8 7.5 2.8s7.5-1.25 7.5-2.8v-13" />
          <path d="M4.5 12c0 1.55 3.36 2.8 7.5 2.8s7.5-1.25 7.5-2.8" />
        </svg>
      </div>

      <h1 class="welcome-title">Welcome to Kestrel</h1>
      <p class="welcome-text">
        Connect to a SQLite, MySQL, MariaDB or Redis database to start
        exploring and querying your data.
      </p>

      <div class="engine-chips" aria-hidden="true">
        {#each engines as engine (engine)}
          <span class="engine-chip">{engine}</span>
        {/each}
      </div>

      <div class="welcome-actions">
        <button class="btn btn-primary" type="button">
          <svg
            width="14"
            height="14"
            viewBox="0 0 24 24"
            fill="none"
            stroke="currentColor"
            stroke-width="2.4"
            stroke-linecap="round"
            aria-hidden="true"
          >
            <path d="M12 5v14M5 12h14" />
          </svg>
          New Connection
        </button>
        <button class="btn btn-ghost" type="button">Explore features</button>
      </div>
    </div>
  </main>
</div>