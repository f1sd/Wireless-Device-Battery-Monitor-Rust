# Драйверы BatteryHub

Код из [BatteryHub](https://github.com/krisgfx9/Wireless-Device-Battery-Monitor), коммит
`5bcc972bc8a8174be7217dc72f2e808154b303bd`, GPL-3.0-or-later. Файлы не изменены.

Свой здесь только `bridge.cpp`: он вызывает драйверы и отдаёт результат программе на Rust.

Чтобы обновить драйверы, скопируйте из оригинала `src/drivers` и файлы, которые лежат рядом с этим README,
а новые функции `Poll…` добавьте в список в `bridge.cpp` в том же порядке, что в `src/devices.cpp`.
