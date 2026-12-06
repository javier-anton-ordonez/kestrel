/** Presentation of the query-history entries of the SQL workspace (KES-8):
 *  what the panel puts on each row. The store already answers per connection
 *  and newest first, so what is left here is the things a renderer cannot
 *  decide on its own — how much of the script fits on one line, how the
 *  instant reads, and how an execution count shows — and all of them are
 *  pure, so they are tested without a webview. */

const MONTHS = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];

/** The script flattened to one line, cut to `limit` characters with an
 *  ellipsis so a whole script never grows the row it sits in. */
export function historyPreview(sql: string, limit = 80): string {
  const flat = sql.replace(/\s+/g, " ").trim();
  const chars = [...flat];
  if (chars.length <= limit) return flat;
  return `${chars.slice(0, limit - 1).join("")}…`;
}

/** How the run's instant reads in the row: "Today 14:05" / "Yesterday 23:59"
 *  for the two days a person looks for, and the date otherwise — with the
 *  year only when it is not the year on screen. */
export function historyWhen(ranAtMs: number, now: number): string {
  const at = new Date(ranAtMs);
  const today = new Date(now);
  const time = `${pad(at.getHours())}:${pad(at.getMinutes())}`;
  const startOf = (date: Date) =>
    new Date(date.getFullYear(), date.getMonth(), date.getDate()).getTime();
  const daysApart = Math.round((startOf(today) - startOf(at)) / 86_400_000);
  if (daysApart === 0) return `Today ${time}`;
  if (daysApart === 1) return `Yesterday ${time}`;
  const date = `${at.getDate()} ${MONTHS[at.getMonth()]}`;
  return at.getFullYear() === today.getFullYear()
    ? `${date} ${time}`
    : `${date} ${at.getFullYear()} ${time}`;
}

/** The repeat badge the row carries next to the instant: null while the
 *  statement ran once — the row shows no counter — and `×N` from the second
 *  execution on, N being the total of executions. */
export function historyRunsBadge(runs: number): string | null {
  if (runs <= 1) return null;
  return `×${runs}`;
}

function pad(value: number): string {
  return String(value).padStart(2, "0");
}
