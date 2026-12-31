# Xbox Game Bar widget and Game Mode (issue #157)

Researched 2026-12-31. Recommendation: do neither.

- **Game Bar widget.** A widget is a UWP XAML app whose view Game Bar shows ([overview](https://learn.microsoft.com/en-us/gaming/game-bar/overview)),
  declared in an app package's manifest and shipped through the Microsoft Store, or as an MSIX installed beside a desktop program
  ([distribution](https://learn.microsoft.com/en-us/gaming/game-bar/guide/distribution)). `rcd` is one plain executable with its own window: it would need a second program in another
  toolkit, a package, a signing certificate and a channel between the two. What such a widget could show (pause, save states, recording)
  is on hotkeys and in the window already.
- **Game Mode.** Windows applies it to the games it recognises with no work by the developer, and its programming interface is deprecated
  since Windows 10 1809 ([Game Mode](https://learn.microsoft.com/en-us/previous-versions/windows/desktop/gamemode/game-mode-portal)). No documented way was found for a desktop program to register itself. A user can tick "Remember this is
  a game" in Game Bar's settings (Win+G) while `rcd` is in front; capture (Win+Alt+R) works without it.
- **When to look again:** if retroclawd is ever shipped as an MSIX for another reason.
