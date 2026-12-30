# goKeys

## Desktop UI work

Before changing onboarding, permissions, settings, menus, controls or motion, read
[the approved Guided Setup A guide](docs/gokeys/ui/guided-setup/README.md).
Open its [interactive reference](docs/gokeys/ui/guided-setup/preview.html) and use
[tokens.css](docs/gokeys/ui/guided-setup/tokens.css) for design decisions. The earlier
Fluent shell in `docs/04-ui-options.md` and `docs/gokeys/ui/design.html` is historical.

- Keep changes within the requested surface. The preview simulates permissions and
  donations. Keep its mock data, review toolbar and sample QR outside the app bundle.
- For the live app, read [apps/settings/README.md](apps/settings/README.md). Extend
  the existing shared styles, `Menu`, `Tip` and shortcut recorder. Preserve the
  daemon's state, keyboard focus and edits during live updates.
- Run `node apps/settings/check-design.mjs` and the applicable
  [UI checks](docs/gokeys/ui/guided-setup/README.md#verification). Inspect the
  changed surface in both themes, including keyboard and reduced-motion states.
  Report which surface you tested and any checks you could not run.
