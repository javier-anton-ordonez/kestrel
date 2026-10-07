import { test } from "node:test";
import assert from "node:assert/strict";
import { loadComponent, mountComponent } from "./componentHarness.ts";

test("the harness renders a component and its handler reaches the DOM", async () => {
  const NoticeBanner = await loadComponent<Record<string, unknown>>(
    new URL("../components/NoticeBanner.svelte", import.meta.url).href,
  );
  let dismissals = 0;
  const mounted = mountComponent(NoticeBanner, {
    notice: { tone: "error", message: "Import failed", path: "/tmp/rows.csv" },
    onDismiss: () => {
      dismissals += 1;
    },
  });
  assert.match(mounted.text(), /Import failed/);
  assert.match(mounted.text(), /\/tmp\/rows\.csv/);
  const button = mounted.query<HTMLButtonElement>("button.notice-dismiss");
  assert.ok(button, "the dismiss control is rendered");
  button.click();
  assert.equal(dismissals, 1, "the click reached the component's handler");
  mounted.unmount();
});

test("a prop assigned on the mounted proxy redraws the component", async () => {
  const NoticeBanner = await loadComponent<Record<string, unknown>>(
    new URL("../components/NoticeBanner.svelte", import.meta.url).href,
  );
  const mounted = mountComponent(NoticeBanner, {
    notice: { tone: "status", message: "First", path: null },
  });
  assert.match(mounted.text(), /First/);
  mounted.props.notice = { tone: "status", message: "Second", path: null };
  mounted.flush();
  assert.match(mounted.text(), /Second/);
  assert.doesNotMatch(mounted.text(), /First/);
  mounted.unmount();
});