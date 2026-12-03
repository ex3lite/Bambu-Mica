# Эталонный кадр Prepare в Bambu Studio 02.09.02.62

Сценарий запускает официальный Ubuntu 24.04 AppImage в Docker на Apple Silicon. Внутренний Xvfb работает при 1440 × 960 и 96 dpi. Каталог конфигурации создаётся заново по приложенному файлу. Контейнер запускается с выключенной сетью и отдельным дисплеем. Из программ на Mac нужны Docker CLI с работающим движком, Bash и curl.

Скачайте файл релиза и укажите новый каталог для снимков. Скрипт проверяет SHA-256 перед запуском. Docker загружает зависимости при первой сборке.

```sh
curl -fL --retry 3 --retry-all-errors -C - -o BambuStudio.AppImage \
  https://github.com/bambulab/BambuStudio/releases/download/v02.09.02.62/BambuStudio_ubu24-v02.09.02.62-20261124164959.AppImage
./capture.sh BambuStudio.AppImage ./capture-output-p1s
./capture.sh BambuStudio.AppImage ./capture-output-a1-mini a1-mini
```

В каждом из трёх положений скрипт сохраняет полный снимок и копию клиентской области. Первая и третья пары показывают Prepare строго сверху, между ними находится контрольный снимок сверху и спереди. Сценарий проверяет цвета в двух точках перед сохранением. Оконная геометрия X11 записывается вместе с PNG. При текущей конфигурации клиент занимает 1440 × 941 пиксель с началом (0, 19). Тему, локаль, эмулятор и драйвер фиксирует Dockerfile, версии пакетов берутся из действующих репозиториев дистрибутивов.

Для P1S выбран профиль 0,4 мм и 0.20mm Standard, для A1 mini — профиль 0,6 мм и штатный 0.30mm Standard. Оба используют Bambu PLA Basic и Bambu Textured PEI Plate. Выбор из сохранённой Studio конфигурации записывается в `preset-selection.txt`. [Профиль A1 mini в точном теге](https://github.com/bambulab/BambuStudio/blob/23a33758933e712c6041e1f8f135f7d6b50004aa/resources/profiles/BBL/machine/Bambu%20Lab%20A1%20mini%200.6%20nozzle.json)

Проекция ортографическая, интерфейс на английском в простом режиме. Снимки относятся к GTK-версии официального релиза. [Релиз производителя](https://github.com/bambulab/BambuStudio/releases/tag/v02.09.02.62)
