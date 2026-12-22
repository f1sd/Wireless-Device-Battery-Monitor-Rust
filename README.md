# BatteryRust

Заряд HyperX Cloud III Wireless и ATK A9 Ultimate слева от трея Windows 10/11.

Это уменьшенный перенос на Rust программы
[BatteryHub](https://github.com/krisgfx9/Wireless-Device-Battery-Monitor) (C++).
Лицензия та же: GPL-3.0-or-later, см. LICENSE. Сведения о кадрах ATK сверены также с
[mouse_tray](https://github.com/Fan4Metal/mouse_tray) и [HaloBattery](https://github.com/HeyOkay/HaloBattery).

## Скачать

**[Скачать BatteryRust.exe](https://github.com/f1sd/Wireless-Device-Battery-Monitor-Rust/raw/main/BatteryRust.exe)** (версия 0.1.1, 371 КБ)

Положите файл в постоянную папку и запустите. Установка не нужна. При первом запуске включается автозапуск,
отключить его можно в меню по правому клику. Файл не подписан, поэтому Windows может показать предупреждение:
«Подробнее», затем «Выполнить в любом случае».

Запущена на настоящих HyperX Cloud III Wireless и ATK A9 Ultimate: оба определяются автоматически, заряд показывается.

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
