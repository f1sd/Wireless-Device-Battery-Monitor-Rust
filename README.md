# BatteryRust

**Заряд беспроводных мышей, наушников, клавиатур и геймпадов прямо на панели задач Windows 10/11.**

![Заряд наушников и мыши на панели задач](docs/taskbar.png)

Один файл .exe без установки. Устройства находятся сами, фирменные программы обычно не нужны.

### [⬇ Скачать BatteryRust.exe](https://github.com/f1sd/Wireless-Device-Battery-Monitor-Rust/raw/main/BatteryRust.exe)

Версия 0.2.1, 2,4 МБ

## Возможности

- **Заряд рядом с треем.** Иконка, процент и полоска уровня для каждого устройства.
- **Индикатор зарядки.** Синяя молния, пока устройство заряжается, зелёная галочка, когда заряжено.
- **Проводной режим.** Если устройство работает по кабелю и батареи у него нет, вместо процента нарисован провод.
- **Автоопределение.** При запуске и при подключении приёмника или кабеля.
- **История заряда.** График за 24 часа, 7 и 30 дней по каждому устройству.
- **Низкий заряд видно сразу.** При 20% и ниже цифры становятся красными.
- **Спящее устройство не пропадает.** Последний известный заряд остаётся, но тусклым, даже после перезапуска программы.
- **Автозапуск с Windows.** Включается при первом запуске, отключается в меню.

![Окно истории заряда](docs/history.png)

*Окно истории, пример с условными данными.*

## Как пользоваться

1. Положите `BatteryRust.exe` в постоянную папку и запустите.
2. Windows может предупредить о неизвестном издателе, потому что файл не подписан: «Подробнее», затем «Выполнить в любом случае».
3. Заряд появится слева от трея.

| Действие | Что произойдёт |
| --- | --- |
| Навести курсор | Названия устройств и время последнего замера |
| Левый клик | История заряда |
| Правый клик | Меню: показать или скрыть устройство, интервал проверки, положение, автозапуск, выход |

Чтобы обновиться, скачайте новый файл и запустите: старая копия закроется сама.

## Какие устройства поддерживаются

Для опроса используются драйверы [BatteryHub](https://github.com/krisgfx9/Wireless-Device-Battery-Monitor), в том числе для этих фирм:

| Тип | Фирмы |
| --- | --- |
| **Мыши** | Logitech, Razer, SteelSeries, Corsair, Glorious, WLMouse, MCHOSE, ATK / VXE, VGN, Pulsar, LAMZU, Finalmouse, G-Wolves, Ninjutso, VAXEE, ZOWIE, Endgame Gear, Scyrox, Kysona, Hitscan, RAWM, Darmoshark, AULA, AJAZZ, Attack Shark, Redragon, Rapoo, DAREU, Keychron, MSI, ASUS ROG |
| **Наушники** | HyperX, Logitech, Razer, SteelSeries, Corsair, MCHOSE, ATK, Audeze, ASTRO, JBL, Jabra, Sony, Turtle Beach, AKG, NZXT, HECATE, Samsung Galaxy Buds, AirPods / Beats, Nothing, Soundcore |
| **Клавиатуры** | MCHOSE, AULA, AJAZZ, ATK, VGN, NuPhy, Akko, CHERRY, Royal Kludge, EPOMAKER, Lofree, Wobkey |
| **Геймпады** | PlayStation, Xbox, 8BitDo, GameSir, Flydigi, BEITONG |

Кроме них, показываются Bluetooth-устройства, заряд которых знает сама Windows.

Поддерживаются не все модели каждой фирмы. Точный список с моделями и оговорками есть в
[таблице BatteryHub](https://github.com/krisgfx9/Wireless-Device-Battery-Monitor#supported-devices).

**Проверено на этой программе:** HyperX Cloud III S Wireless и ATK A9 Ultimate. Остальное проверяли
автор и пользователи BatteryHub.

### Если устройства нет

Правый клик → **Нет моего устройства**:

- **Пробовать неизвестные устройства.** Программа попробует протоколы, общие для многих фирм.
- **Мышь вручную** и **Наушники вручную.** Можно указать устройство самому.

Не помогло? Выберите в меню **Отчёт об устройствах** и приложите текст к
[новому issue](https://github.com/f1sd/Wireless-Device-Battery-Monitor-Rust/issues/new).

## Нагрузка на компьютер

- Между проверками программа спит. По умолчанию заряд проверяется раз в минуту, интервал можно увеличить до 15 минут.
- Каждую минуту опрашиваются только найденные устройства. Полный поиск идёт при запуске, при подключении устройства и раз в 10 минут.
- Полоска перерисовывается, только когда что-то изменилось.
- Если за ПК никого нет больше минуты, опрос останавливается.

## Приватность

Программа ничего не отправляет в интернет. Она хранит на вашем компьютере:

- историю за 30 дней: `%LOCALAPPDATA%\BatteryRust\history2.csv`
- настройки: `HKCU\Software\BatteryRust` в реестре

## Ограничения

- Полоска показывается только на основном мониторе и на горизонтальной панели задач.
- Если она закрывает другой виджет, сдвиньте её: правый клик → **Положение**.

## Сборка

Нужны [Rust](https://rustup.rs) и компилятор C++ (Visual Studio Build Tools или MinGW-w64).

```
cargo build --release
```

Результат: `target\release\battery-rs.exe`. Тесты: `cargo test`.

<details>
<summary>Устройство проекта</summary>

- `src/app.rs`: меню и опрос
- `src/devices.rs`: список устройств
- `src/strip.rs`: полоска на панели задач
- `src/history.rs`, `src/graph.rs`: история и график
- `src/settings.rs`: настройки и автозапуск
- `src/protocol.rs`, `src/hid.rs`: запасные протоколы ATK и HyperX на Rust
- `src/drivers.rs`, `cpp/bridge.cpp`: связь с драйверами
- `cpp/`: драйверы BatteryHub на C++

</details>

## Благодарности и лицензия

Окно, меню, история и опрос написаны на Rust. Драйверы устройств взяты из
[BatteryHub](https://github.com/krisgfx9/Wireless-Device-Battery-Monitor) (автор krisgfx9) и остались на C++.
Протоколы ATK сверены также с [mouse_tray](https://github.com/Fan4Metal/mouse_tray) и
[HaloBattery](https://github.com/HeyOkay/HaloBattery).

Лицензия [GPL-3.0-or-later](LICENSE), как у BatteryHub. Сведения о стороннем коде: [cpp/THIRD_PARTY_NOTICES.txt](cpp/THIRD_PARTY_NOTICES.txt).
