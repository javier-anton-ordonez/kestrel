//! The control help the SQL and Python editors keep behind the `?` icon of
//! their status line. Each list is the exact content the status line used to
//! print inline as one long phrase, split into shortcut/description pairs so it
//! can be presented as rows: the workspace that owns the editor hands the right
//! list over, and the component only decides when to reveal it.

export type HelpEntry = {
  keys: string;
  what: string;
};

export const SQL_HELP: HelpEntry[] = [
  { keys: "Ctrl/⌘+Enter", what: "runs the script" },
  { keys: "Ctrl/⌘+Shift+Enter", what: "runs the statement on this line" },
  { keys: "Escape", what: "leaves insert mode" },
  {
    keys: "Tab",
    what: "indents while inserting and moves the focus out of the editor in normal mode",
  },
];

export const PYTHON_HELP: HelpEntry[] = [
  { keys: "Ctrl/⌘+Enter", what: "runs the script" },
  { keys: "Ctrl/⌘+S", what: "saves it" },
  {
    keys: "Tab",
    what: "indents while inserting and moves the focus out of the editor in normal mode",
  },
];
