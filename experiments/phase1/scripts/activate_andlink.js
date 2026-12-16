// KWin script used only to focus the Experiment E toplevel for the synthetic input injection.
let w = workspace.windowList().find(w => w.caption === "Andlink Phase 1 Android Frame");
if (w) { workspace.activeWindow = w; }
for (const w2 of workspace.windowList()) {
  console.log("ANDLINKWIN", w2.caption, w2.resourceClass, w2.frameGeometry, w2.active);
}
