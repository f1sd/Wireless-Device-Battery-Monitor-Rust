# BatteryRust

Заряд HyperX Cloud III Wireless и ATK A9 Ultimate слева от трея Windows 10/11.

Это уменьшенный перенос на Rust программы
[BatteryHub](https://github.com/krisgfx9/Wireless-Device-Battery-Monitor) (C++).
Лицензия та же: GPL-3.0-or-later, см. LICENSE. Сведения о кадрах ATK сверены также с
[mouse_tray](https://github.com/Fan4Metal/mouse_tray) и [HaloBattery](https://github.com/HeyOkay/HaloBattery).

## Сборка

На Windows с установленным Rust: `cargo build --release`, результат в `target\release\battery-rs.exe`.
Тесты: `cargo test`.

## Что где

- `src/protocol.rs`: протоколы и автоопределение
- `src/hid.rs`: обмен с USB-устройствами
- `src/strip.rs`: полоска на панели задач
- `src/history.rs`, `src/graph.rs`: история и график
- `src/app.rs`: меню и опрос
- `src/settings.rs`: настройки (`HKCU\Software\BatteryRust`) и автозапуск

История: `%LOCALAPPDATA%\BatteryRust\history.csv`, хранится 30 дней.
