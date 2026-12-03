# Перенос Bambu Studio 2.9.2 в Bambu Mica

Исследование от 3 декабря 2026 года. Цель форка — дать владельцам принтеров семейства Bambu Lab привычный путь от открытия проекта до выбора катушки, нарезки и подготовки задания. Воспроизводим вид и поведение Studio вплоть до печатной пластины. Когда предлагаем улучшение, сохраняем исходный сценарий для сравнения и записываем, какую проблему решает изменение.

## На чём основано сравнение

| Эталон | Что проверено |
| --- | --- |
| macOS DMG из официального релиза | 255 245 147 байт, SHA-256 `bcd8bbec4b95e673badb156de56fe6a9d86987425a7cf7d89807771373a20213`. Размер и хеш файла совпали с опубликованными GitHub. Образ подключили только для чтения, извлекли `BambuStudio.app` и отключили том. [Метаданные релиза][release-api] |
| Приложение внутри DMG | `CFBundleShortVersionString` равен `02.09.02.62`, идентификатор `com.bambulab.bambu-studio`. В Mach-O есть `arm64` и `x86_64`. В ресурсах есть `profiles/BBL`, `images`, `shaders`, переводы, а также `web/fila_manager`, `web/device_page` и `web/device_page_html`. |
| Исходный код Studio | Тег `v02.09.02.62`, коммит `23a33758933e712c6041e1f8f135f7d6b50004aa`. На Mac сохранён полный Git-клон. В открытом дереве есть нативная оболочка, рендер, профили, ядро нарезки и исходники веб-интерфейса менеджера катушек. Производитель указывает AGPLv3 для Studio и несвободные зависимости у необязательного сетевого плагина. [Релиз][release] · [Лицензия и граница плагина][license] |
| Исходное состояние Mica | `6af3f84d06a3ccb8ee74bd2ae4b3b59f5ce5cdca`. Приложение на Rust/egui/wgpu умеет отрисовать интерфейс в PNG без окна. Оно уже читает Orca-профили и геометрию пластины. Кадры оригинального macOS-интерфейса Studio в этой проверке ещё не получены. [Безоконный рендер][shot] · [Рендер пластины][mica-bed] |

**Побайтная сверка поставки.** Сравнили Git blob ID ресурсов внутри DMG с деревом тега. Совпали все 12 файлов: описание модели P1S, профили 0,4 и 0,2 мм, оба их общих предка, шаблон смены филамента P1S 0,4 мм, STL пластины, оба одноимённых SVG логотипа, левая и нижняя маркировки Textured PEI и большое изображение этой пластины для выбора типа. Повторить для одного ресурса можно командами ниже. `APP` указывает на извлечённый пакет, `SRC` — на клон Studio.

```sh
ASSET='profiles/BBL/bbl-3dp-X1.stl'
git hash-object "$APP/Contents/Resources/$ASSET"
git -C "$SRC" rev-parse "v02.09.02.62:resources/$ASSET"
```

## Печатная пластина P1S

| Деталь | Что задаёт оригинал | Как сравнить с Mica |
| --- | --- | --- |
| Форма листа | Для модели `C12` профиль называет `bbl-3dp-X1.stl` и `bbl-3dp-logo.svg`. В STL 1 016 треугольников. Пределы вершин в мм: X от 0 до 258, Y от −10 до 266, Z от −0,4 до 0. [Профиль модели][p1s] · [STL][stl] | Сравнить силуэт сверху, профиль передней кромки при малом наклоне, выступы, толщину и положение относительно начала координат. |
| Доступная область | Профиль задаёт квадрат 256 × 256 мм. Для сопла 0,4 мм в углу исключён прямоугольник с вершинами `(0,0)`, `(18,0)`, `(18,28)`, `(0,28)`. [Машинный профиль][nozzle] · [Общий профиль][common] | Поставить деталь внутри поля, затем сдвинуть в исключённую область и за внешний край. Сопоставить контур, предупреждение и доступность нарезки. |
| Сетка | В `PartPlateList::calc_gridlines` шаг 10 мм. Каждая пятая линия выделена. `render_grid` задаёт толщины 1 и 2 с учётом масштаба, а цвет зависит от темы, выбора пластины и вида снизу. В Mica уже есть шаги 10 и 50 мм. [Сетка Studio][grid] · [Сетка Mica][mica-grid] | Сверить фазу от начала координат, обрезку сетки, толщины и цвета при 1× и 2×, на выбранной и на соседней пластине. |
| Тип и маркировка | По умолчанию в профиле P1S указан `Textured PEI Plate`. Для этого типа Studio использует `btPTE`. `init_bed_type_info` задаёт отдельные SVG для левой и нижней маркировок и поправки профиля, а `render_logo` собирает слои. `profiles/BBL/bbl-3dp-logo.svg` и `images/bbl-3dp-logo.svg` имеют разные размеры и содержимое. [Типы пластин][bed-types] · [Слои][logos] · [Размещение маркировки][markings] | Отдельно измерить размер, ориентацию и отступ каждой надписи. Визуальные ресурсы привязывать к полному пути. Миниатюра из выбора пластины служит эталоном только для этого элемента интерфейса. |
| Камера и управление | Проекцию и обзор задаёт камера, номер, имя и действия каждой пластины рисует `PartPlate`. В Mica этим занимаются камера, сцена и элементы управления пластинами. [Камера Studio][camera] · [Камера Mica][mica-camera] | Снять пустой стол сверху, наклонный вид, вид снизу и две пластины с переключением. Повторить одинаковый поворот, приближение, наведение и выбор. Асимметричная деталь с метками X/Y выявит переворот осей. |

Для первой визуальной пары фиксируем P1S 0,4 мм, Textured PEI, пустой проект, окно 1440 × 960 логических точек, одну тему и язык. Сохраняем размер самого viewport, масштаб дисплея, проекцию и позу камеры. Сначала дважды снимаем один кадр Studio и измеряем собственный разброс. Затем делаем наложение и разность изображений Mica и Studio. Проверяем углы листа, засечки сетки, рамки надписей и границы панелей. Предварительная цель — расхождение опорных точек до одной логической точки в виде сверху при совпадающем viewport. Если оригинал воспроизводится с большим разбросом, сохраняем оба кадра и уточняем метод измерения. Числа из профиля и решение о попадании в исключённую область сверяем отдельно, в миллиметрах.

Снимки Studio получаем на изолированном дисплее или через проверенную безоконную сборку эталона. Сначала подтверждаем, что изменившееся состояние действительно попало в следующий кадр. Для пустого P1S уже есть пара снимков и измерение границ пластины. Эталон снят в официальной Linux-сборке того же релиза. [Кадры и условия сравнения](prepare/README.md). Для Mica используем штатный `--screenshot`. Физический экран и фокус владельца для этих проверок не нужны.

## Очередь исследования

| Этап | Что исследуем в Studio и где меняем Mica | Результат, по которому можно принять этап |
| --- | --- | --- |
| 0. Эталон | DMG, коммит, архитектуры, профили и графика сверены. | Версия и хеши проверены. Два запуска Linux-клиента с чистой конфигурацией воспроизвели одинаковые кадры Prepare. |
| 1. Prepare и стол | Начать с пустого P1S. Разложить экран на вкладки, левую панель принтера, пластины, филаментов и процесса, 3D-область, инструменты и действия Slice/Print. Проверить порядок, размеры, сворачивание, состояние без модели и с выбранной моделью. В Mica начать с `panels/sidebar.rs`, `scene/bed.rs`, `scene/bed_assets.rs` и камеры. [Главное окно Studio][frame] · [Plater][plater] · [Панель Mica][sidebar] | Получены парные кадры P1S 0,4 и A1 mini 0,6 мм. В виде сверху отклонение каждой измеренной границы не превышает 1 пикселя. Профили выбирают изображения машины, пластины и доступные варианты Nozzle Flow. Дальше проверяем исключённую зону с деталью, выделение и смену пластины. [Кадры и измерения](prepare/README.md). |
| 2. Профиль и 3MF | Проследить от полей 3MF до активных пресетов, диаметра сопла и конфигурации, полученной движком. У P1S 0,2 мм профиль наследует вариант 0,4 мм. У 0,4 мм по умолчанию процесс `0.20mm Standard @BBL X1C`. Название процесса само по себе не определяет принтер. При повторном открытии уже наблюдалось сочетание P1S в проекте и Prusa в поле принтера Mica. [Профиль][nozzle] · [Чтение и запись 3MF][3mf] · [Импорт проекта Mica][mica-import] | Один асимметричный объект и две пластины. После сохранения и повторного открытия сверить номер пластины, координаты, угол, сопло и фактическую конфигурацию нарезки. Повторить в чистой и в настроенной сессиях, затем для 0,2 мм и отсутствующего пресета. |
| 3. Filament Manager и AMS | Проследить маршрут карточки от React-экрана через `FilamentManagerVM`, локальное хранилище и `NetworkAgent`. В Mica расширить `My filaments` для физической катушки. Отдельно хранить профиль материала, ID катушки и слот AMS. [Веб-интерфейс][fil-ui] · [Модель представления][fil-vm] · [Хранилище и адаптер][fil-store] · [Модель Mica][mica-fil] | Импорт локального снимка дважды. Две одинаковые по виду катушки с разным остатком выбираются отдельно, пустой вес отличается от нуля, перемещение между слотами сохраняет ID. Для публичного теста использовать искусственные данные. Первое улучшение — остаток и слот прямо при выборе катушки в Prepare. |
| 4. Нарезка и Preview | Подготовить одноцветную деталь и три пояса A → B → A с одним физическим соплом. Сверить G-code, продувку до возврата на модель, первый слой, легенду, ползунок и статистику. По отдельности сравнить редактируемый `.3mf` и готовый `.gcode.3mf`. При сравнении содержимого архива сохранять порядок команд и физические единицы. [Ядро Studio][gcode] · [Preview Studio][preview] · [Смена инструмента Mica][mica-change] | Одноцветный куб проходит экспорт Marlin и открывается в Preview на штатных P1S и A1 mini. Для двух профилей сохранены обе пары G-code и кадров, измерены различия путей и статистики. [Сравнение с оригиналом](preview/marlin/README.md). Проверены пустой Preview после Slice, открытие отдельного G-code, шаг верхних линий, геометрия сетки стола и влияние сглаживания. [Кадры и измерения](preview/marlin/interface.md). Контур сквозного отверстия измерен по всем слоям [блока Ø8 мм](preview/marlin/hole-block/README.md). Смены A → B → A и соответствие слотам AMS требуют отдельной проверки. |
| 5. Device и подготовка задания | Составить таблицу состояний без устройства, при подключении, загрузке, подтверждении, потере связи и возврате. Сопоставить AMS, прогресс и причины недоступности действий. Начать с воспроизведения ответов в локальном имитаторе. [Сопоставление материалов][mapping] · [Задание Studio][printjob] · [Интерфейс принтеров Mica][host] | По одному и тому же сценарию совпадают состояние экрана и журнал вызовов. Разрыв связи после принятия файла не создаёт второе задание. Реальная печать и облачный вход — отдельные проверки. |
| 6. Остальной интерфейс | Home, Project, Calibration, условная вкладка Multi-device, настройки, диалоги импорта и ошибок. Для каждого экрана записать путь входа, данные, условия доступности, поведение Enter/Esc, фокус и возврат назад. Проверить RU/EN, обе темы и масштаб. [Регистрация вкладок][frame] | Реестр показывает, какие состояния подтверждены кадром и сценарием, какие изучены только по коду и где сознательно улучшили исходное поведение. |

Для каждого переноса сохраняем версию эталона, вход, действия, ожидаемый результат, результат Mica и первое расхождение. Улучшение сопровождается своей проверкой. Например, предупреждение о конфликте профилей должно называть оба принтера до нарезки. Для заимствованного кода фиксируем исходный коммит, функцию и изменения по [правилам форка](../PROVENANCE.md). Для графики отмечаем происхождение и условия поставки каждого используемого ресурса.

[release-api]: https://api.github.com/repos/bambulab/BambuStudio/releases/tags/v02.09.02.62
[release]: https://github.com/bambulab/BambuStudio/releases/tag/v02.09.02.62
[license]: https://github.com/bambulab/BambuStudio/blob/23a33758933e712c6041e1f8f135f7d6b50004aa/README.md#license
[p1s]: https://github.com/bambulab/BambuStudio/blob/23a33758933e712c6041e1f8f135f7d6b50004aa/resources/profiles/BBL/machine/Bambu%20Lab%20P1S.json
[nozzle]: https://github.com/bambulab/BambuStudio/blob/23a33758933e712c6041e1f8f135f7d6b50004aa/resources/profiles/BBL/machine/Bambu%20Lab%20P1S%200.4%20nozzle.json
[common]: https://github.com/bambulab/BambuStudio/blob/23a33758933e712c6041e1f8f135f7d6b50004aa/resources/profiles/BBL/machine/fdm_bbl_3dp_001_common.json
[stl]: https://github.com/bambulab/BambuStudio/blob/23a33758933e712c6041e1f8f135f7d6b50004aa/resources/profiles/BBL/bbl-3dp-X1.stl
[grid]: https://github.com/bambulab/BambuStudio/blob/23a33758933e712c6041e1f8f135f7d6b50004aa/src/slic3r/GUI/PartPlate.cpp#L4786
[logos]: https://github.com/bambulab/BambuStudio/blob/23a33758933e712c6041e1f8f135f7d6b50004aa/src/slic3r/GUI/PartPlate.cpp#L618
[markings]: https://github.com/bambulab/BambuStudio/blob/23a33758933e712c6041e1f8f135f7d6b50004aa/src/slic3r/GUI/PartPlate.cpp#L7966
[bed-types]: https://github.com/bambulab/BambuStudio/blob/23a33758933e712c6041e1f8f135f7d6b50004aa/src/libslic3r/PrintConfig.cpp#L1047
[camera]: https://github.com/bambulab/BambuStudio/blob/23a33758933e712c6041e1f8f135f7d6b50004aa/src/slic3r/GUI/Camera.cpp
[frame]: https://github.com/bambulab/BambuStudio/blob/23a33758933e712c6041e1f8f135f7d6b50004aa/src/slic3r/GUI/MainFrame.cpp#L1634
[plater]: https://github.com/bambulab/BambuStudio/blob/23a33758933e712c6041e1f8f135f7d6b50004aa/src/slic3r/GUI/Plater.cpp
[3mf]: https://github.com/bambulab/BambuStudio/blob/23a33758933e712c6041e1f8f135f7d6b50004aa/src/libslic3r/Format/bbs_3mf.cpp
[fil-ui]: https://github.com/bambulab/BambuStudio/blob/23a33758933e712c6041e1f8f135f7d6b50004aa/src/slic3r/GUI/DeviceWeb/device_page/src/features/filament-manager/FilamentManagerPage.tsx
[fil-vm]: https://github.com/bambulab/BambuStudio/blob/23a33758933e712c6041e1f8f135f7d6b50004aa/src/slic3r/GUI/DeviceWeb/ViewModels/FilamentManager/FilamentManagerVM.cpp
[fil-store]: https://github.com/bambulab/BambuStudio/tree/23a33758933e712c6041e1f8f135f7d6b50004aa/src/slic3r/GUI/fila_manager
[gcode]: https://github.com/bambulab/BambuStudio/blob/23a33758933e712c6041e1f8f135f7d6b50004aa/src/libslic3r/GCode.cpp
[preview]: https://github.com/bambulab/BambuStudio/blob/23a33758933e712c6041e1f8f135f7d6b50004aa/src/slic3r/GUI/GCodeViewer.cpp
[mapping]: https://github.com/bambulab/BambuStudio/blob/23a33758933e712c6041e1f8f135f7d6b50004aa/src/slic3r/GUI/FilamentMapPanel.cpp
[printjob]: https://github.com/bambulab/BambuStudio/blob/23a33758933e712c6041e1f8f135f7d6b50004aa/src/slic3r/GUI/Jobs/PrintJob.cpp
[shot]: https://github.com/ex3lite/Bambu-Mica/blob/6af3f84d06a3ccb8ee74bd2ae4b3b59f5ce5cdca/crates/mica-gui/src/screenshot.rs
[mica-bed]: https://github.com/ex3lite/Bambu-Mica/blob/6af3f84d06a3ccb8ee74bd2ae4b3b59f5ce5cdca/crates/mica-gui/src/scene/bed_assets.rs
[mica-grid]: https://github.com/ex3lite/Bambu-Mica/blob/6af3f84d06a3ccb8ee74bd2ae4b3b59f5ce5cdca/crates/mica-gui/src/scene/bed.rs
[mica-camera]: https://github.com/ex3lite/Bambu-Mica/blob/6af3f84d06a3ccb8ee74bd2ae4b3b59f5ce5cdca/crates/mica-gui/src/scene/camera.rs
[sidebar]: https://github.com/ex3lite/Bambu-Mica/blob/6af3f84d06a3ccb8ee74bd2ae4b3b59f5ce5cdca/crates/mica-gui/src/panels/sidebar.rs
[mica-import]: https://github.com/ex3lite/Bambu-Mica/blob/6af3f84d06a3ccb8ee74bd2ae4b3b59f5ce5cdca/docs/gui-project-import.md
[mica-fil]: https://github.com/ex3lite/Bambu-Mica/blob/6af3f84d06a3ccb8ee74bd2ae4b3b59f5ce5cdca/crates/mica-profiles/src/filament_library.rs
[mica-change]: https://github.com/ex3lite/Bambu-Mica/blob/6af3f84d06a3ccb8ee74bd2ae4b3b59f5ce5cdca/crates/mica-gcode/src/orca_toolchange.rs
[host]: https://github.com/ex3lite/Bambu-Mica/blob/6af3f84d06a3ccb8ee74bd2ae4b3b59f5ce5cdca/docs/printhost.md

### 4 декабря 2026 · Режимы Preview и замедление короткого слоя

Меню Color Scheme, шкала Speed, видимость Travel и сводка Summary проверяются щелчками в штатных клиентах. Для одного профиля и камеры сравниваются и шкала, и цвета траекторий. При работе с Bambu клиент загружает оригинальные шрифты Studio из локального каталога ресурсов. [Сравнение интерфейса](preview/marlin/interface.md) · [Prepare](prepare/README.md)

Для A1 mini измеряются движения к точке таймлапса и обратно во время расчёта минимальной длительности слоя. Отдельно отслеживаются геометрия, порядок верхних линий и скорость в штатном профиле на детали со сквозным отверстием. [Траектории, охлаждение и контрольные G-code](preview/marlin/hole-block/README.md)

Перенос Gap infill и коротких соединений сетки проверяется по ходам с положительной экструзией, соседним диагоналям, дугам и ширине каждой дорожки. [G-code и кадры по двум профилям](preview/marlin/gap-and-grid/README.md)
