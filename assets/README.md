# Ассеты

| Путь | Источник | Лицензия |
|---|---|---|
| `icons/` | Логотип проекта (автор — владелец репозитория), `app-icon.png` (1024 × 1024, скруглённые углы прозрачны); `.ico` и PNG разных размеров получены из него | как у проекта |
| `theme/colors.palette` | `desktop-app/lib_ui`, `ui/colors.palette` (коммит, закреплённый в tdesktop) | GPLv3 (tdesktop) |
| `theme/night.tdesktop-theme` | tdesktop, `Telegram/Resources/night.tdesktop-theme` | GPLv3 (tdesktop) |
| `tdesktop-icons/*.png` | tdesktop, `Telegram/Resources/icons/` (имя файла: путь с `/` → `__`); серые маски в трёх масштабах, цвет подставляется из палитры при отрисовке | GPLv3 (tdesktop) |
| `tdesktop-animations/*.tgs` | tdesktop, `Telegram/Resources/animations/` | GPLv3 (tdesktop) |
| `animations/search.tgs` | Наша правка `tdesktop-animations/search.tgs` (лупа пустого поиска): убраны слои граней, теней, бликов и тонких обводок, ручка сделана светлее | GPLv3 (tdesktop) |
| `math/` | `desktop-app/tmath`, `replay/fonts/` (коммит из `crates/math/Cargo.toml`): шрифты TeX для формул | свои у каждого, см. `math/licences/`; код и таблицы — MIT (`math/LICENSE-tmath`, `math/NOTICE-tmath`) |
| `fonts/OpenSans-*.ttf` | `desktop-app/lib_ui`, `fonts/` — Open Sans 1.10, © Google | Apache License 2.0 |

Файлы из tdesktop и `lib_ui` — побайтовые копии; их версии и контрольные суммы хранятся в
`upstream/upstream.lock.toml`, обновляет их `cargo xtask upstream sync`.
