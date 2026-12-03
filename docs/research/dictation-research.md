# Умная диктовка в Telegram: где добавили, как устроена, где веса

Исследование по состоянию на 03.12.2026 (iOS `master` @ `4334a025cf`, Android `master` @ `378037ad3c`).

## 0. Где именно её добавили

### iOS (TelegramMessenger/Telegram-iOS)

| Коммит | Дата | Что |
|---|---|---|
| [`5f48545f`](https://github.com/TelegramMessenger/Telegram-iOS/commit/5f48545f608bc5b8e7ecda79dea6e84dd84dfeab) | 03.11.2026 | `feat(dictation): initial implementation` — UI, жест, модуль `ChatInputDictation` (ещё на распознавателях Apple) |
| [`176f1cfe`](https://github.com/TelegramMessenger/Telegram-iOS/commit/176f1cfe9ff4d29198fac994b2792fee1347f0e4) | 18.11.2026 | Спрятано за флагом Debug Settings «Chat: voice dictation» |
| [`d10d99b3`](https://github.com/TelegramMessenger/Telegram-iOS/commit/d10d99b3fb847555e6b4c05e274a28e31204ca73) | 20.11.2026 | **Главный коммит**: «on-device dictation and voice message transcription (tinyasr + tinylid), on by default» — сквош 118 коммитов |
| `5ebaac7b`, `5083c38d`, `c296b4fe`, `12871ac1`, `55b624a4`, `b8251c46` | 21–26.11 | Обновления tinyasr (версии 3 → 6), выбор языка, настройки |

Ключевые места в коде iOS:

- `submodules/TelegramUI/Components/ChatTextInputMediaRecordingButton/Sources/ChatTextInputDictationTargetView.swift` — цель «→A» вверх-влево от микрофона (жест).
- `submodules/TelegramUI/Components/Chat/ChatTextInputPanelNode/Sources/ChatTextInputPanelDictation.swift` — интеграция в панель ввода.
- `submodules/TelegramUI/Components/Chat/ChatInputDictation/` — UI (живая карточка, свечение на Metal, эффекты текста), загрузка моделей (`ChatInputDictationModels.swift`), запасной распознаватель Apple (`ChatInputDictationSpeechAnalyzer.swift`, `ChatInputDictationAppleRecognizers.swift`).
- `submodules/TelegramUI/Components/Chat/ChatInputDictationEngine/` — движок: `DictationCoordinator.swift`, `TinyASR.swift`, `TinyLIDModel.swift` + подробный `CLAUDE.md`.
- `submodules/TelegramCore/Sources/State/TranscriptionModels.swift` — запрос списка моделей у сервера.
- `third-party/tinyasr`, `third-party/tinylid` — git-сабмодули с Rust-библиотеками.
- **Лучший документ для вас:** `docs/superpowers/specs/2026-11-17-speech-on-device-guide.md` — «гайд по интеграции в клиент Telegram», написанный как раз для сторонних клиентов (сказано, что числа в нём — те, что использует Android).

### Android (TelegramMessenger/Telegram-Android)

Пришло одним релизным коммитом [`b96d8643b0` «update to 13.3.0 (7341)»](https://github.com/TelegramMessenger/Telegram-Android/commit/b96d8643b0) от 29.11.2026 (Android-репозиторий выкладывается только релизными дампами).

- `TMessagesProj/src/main/java/org/telegram/ui/Dictation/` — весь пакет: `DictationController`, `DictationRecognizer`, `DictationAsr`, `DictationLid`, `DictationModels`, `DictationAudio`, `LiveCaptions`, `SpeechSettingsActivity`…
- `TMessagesProj/src/main/java/org/telegram/ui/Components/ChatActivityEnterView.java` — жест (метки `[DICTATION]`), `updateDictationAim()` / `commitDictationGesture()` ≈ стр. 8999–9035.
- `TMessagesProj/jni/tinyasr_jni.c`, `tinylid_jni.c` — JNI-обёртки; `jni/prebuild/build_tinyasr.sh`, `build_tinylid.sh` — сборка; готовые `libtinyasr.a` / `libtinylid.a` под 4 ABI в `jni/prebuild/lib/`; подключение в `jni/CMakeLists.txt`.
- `components/voice/VoiceTranscriber.java` — локальная расшифровка голосовых тем же движком.

## 1. Как устроено

### Жест (Android, дословно по коду)

Во время удержания кнопки записи берётся вектор от точки нажатия до пальца (`dx`, `dy` — положительные влево/вверх):

- «Прицеливание», если `dx > 0 && dy > 0`, расстояние > 16dp и угол `atan2(dy, dx)` в **25–65°**; с гистерезисом 15–75° / 10dp, чтобы не срываться на неровной диагонали.
- Прогресс = проекция на диагональ: `(dx + dy) * √0.5 / 64dp`.
- При ≥ 64dp диктовка **стартует сразу, не дожидаясь отпускания** (как замок), с хаптиком `KEYBOARD_TAP`; остаток касания поглощается (`dictGestureCommitted`).
- Цель «→A» рисуется пилюлей, повёрнутой на −45°, появляется вместе с пилюлей замка.
- Запись голосового при этом отменяется: аудио идёт уже в распознаватель, а не в .ogg.
- Модели «прогреваются» заранее, в момент начала удержания (`DictationAsr.ensure(route)`, `DictationLid.ensureForAsr()`).

### Конвейер распознавания

```
микрофон 16 кГц mono float ──► растущий буфер всей записи
                                 │
           ┌─────────────────────┴──────────────────────┐
           ▼                                            ▼
  tinyasr session (свой поток,                tinylid (язык) на 1/2/5/10 с
  push кусками ≤ 320 мс,                      речи и после пауз
  сон ~40 мс если нет данных)                 (только «речевые» кадры)
           │                                            │
   события JSON:                              уверен в другом языке?
   commit  → дописать к готовому тексту       → новая сессия на другой модели
   partial → заменить «хвост»                   и ПЕРЕИГРАТЬ буфер с начала
   eou     → конец фразы (p > 0.5)
           ▼
   поле ввода = committed + partial  (в реальном времени)
           │
   стоп → tinyasr_session_finish; если язык не подтверждён —
   финальный вердикт tinylid и, при смене модели, полный проход tinyasr_file_*
```

Составные части:

| Компонент | Что это | Размер (gzip) |
|---|---|---|
| **tinyasr** | Rust, C API, без зависимостей и без своих потоков. Модели Zipformer2, трансдьюсеры RNN-T/TDT, int4, формат `.tzf`. Один файл на группу языков. Сам расставляет пунктуацию, заглавные буквы, тайминги слов, есть «end-of-turn»-голова | ~30–37 МБ на пак |
| **Silero VAD** | `silero_vad.onnx`, нужен каждому паку (tinyasr запускает его внутри себя) | ~2 МБ |
| **tinylid** | Определение языка речи: 4-битный энкодер Whisper-tiny, 59 языков + `other` | ~3.9 МБ |

SIMD: NEON (`dotprod`/`i8mm` выбирается в рантайме) на arm64, SSE на x86_64. Режим лучевого поиска (beam): 2 на слабых устройствах, 4 на остальных; потоковый partial всегда жадный. На big.LITTLE рекомендуют привязывать потоки инференса к быстрым ядрам (≥ 60% от max `cpu_capacity`, `sched_setaffinity`) — так в ~4 раза быстрее.

### C API (то, что нужно вызвать из JNI / Swift)

```c
uint32_t tinyasr_version(void);   // отправляется серверу при запросе моделей
tinyasr_models *tinyasr_load(asr_bytes, asr_len, vad_bytes, vad_len, err, err_len);
tinyasr_session *tinyasr_session_new(models, langs /* "ru" */, start_lang, clock /* или NULL */, beam);
const char *tinyasr_session_push(session, pcm, n);   // JSON-массив событий
const char *tinyasr_session_finish(session);
// для готовых файлов (голосовые): tinyasr_file_new / _next / _progress / _free
// многопоточность (опционально): tinyasr_set_threads / tinyasr_set_parallel_for

TinylidModel *tinylid_load(bytes, len);
int32_t tinylid_predict(m, audio, n, sample_rate, exact /* 0 */, probs_out);  // первые 30 с
```

События сессии:

```json
{"type":"commit","words":[{"text":"Привет,","start":0.52,"end":0.9}]}
{"type":"partial","open":[...],"tail":[...]}
{"type":"language","lang":"uk"}
{"type":"eou","at":3.1,"p":0.93}
```

### Выбор языка (важные детали)

- Перед tinylid вырезают тишину: кадры по 30 мс, порог = 10-й перцентиль энергии + 12 дБ (не ниже −55 дБ), ±200 мс вокруг.
- Порог уверенности: <1 с — никогда; 1–2 с — 85%; 2–5 с — 75%; 5–10 с — 60%; ≥10 с — 50%. Сменить уже уверенный язык — только при 80% (иначе ru/uk «прыгают»).
- Стартовый язык: последний, в котором tinylid был уверен для речи пользователя; иначе кандидаты: язык чата → язык приложения → раскладки клавиатуры → локали → страна номера.
- В tinyasr передаётся **один** язык на сессию (у мультиязычного режима найден баг с потерей текста).
- «Правило соседей»: если у пользователя клавиатуры en+ru, украинский из пака `en-ru-uk` не включается, пока его не выбрали явно.

## 2. Где лежат веса

**В приложении весов нет.** Ни iOS, ни Android-сборка их не содержит — они скачиваются с серверов Telegram при первом использовании.

### Как их получает клиент (MTProto, слой ≥ 234)

```
transcriptionModel#00c16f15 document:Document languages:Vector<string> version:int = TranscriptionModel;
messages.getTranscriptionModels#081f6321 version:int = Vector<TranscriptionModel>;
```

- `version` = `tinyasr_version()` вашей вкомпилированной библиотеки; сервер отдаёт только совместимые файлы.
- `languages == ["tinylid"]` → модель языка, `["silero-vad"]` → VAD, всё остальное → пак tinyasr для этих языков.
- Каждый `document` — **gzip** (проверить `1f 8b`, иначе сырые байты). Качается обычным FileLoader, распаковывается во временный файл и переименовывается; рядом запоминается `document.id` (новый id = обновлённая модель, обновлять только по Wi-Fi).
- Запрашивать **с продакшн-аккаунта** (тестовый DC получает пустой список). Кэшировать; повторять раз в сутки, раз в час при пустом списке, после обновления приложения. Flood-лимит 20/мин.
- **Пустой список или ошибка → никакой локальной речи**, весь UI диктовки скрыть.

> ⚠️ Комментарии в коде («every hour while the list is empty, since models may be enabled for your app at any time», в Android — «none for this app yet») намекают, что сервер может включать модели **по api_id приложения**. Для стороннего клиента список вполне может оказаться пустым — проверьте запросом со своим api_id.

### Куда кладутся на устройстве

- **Android:** `context.getFilesDir()/tinyasr/` — `<pack>.tzf` и VAD; tinylid — в `getFilesDir()` (`DictationLid.FILE_NAME`). id документов — в SharedPreferences `speech_doc_<имя файла>`.
- **iOS:** `Application Support/SpeechModels/`.

### Публичные копии тех же файлов

Разработчик библиотек (сотрудник Telegram) держит те же файлы, что раздаёт сервер, в открытых репозиториях:

- **https://github.com/dkaraush/tinyasr/tree/master/models** — `en-ru-uk.tzf.gz` (33.4 МБ), `en-es-it-pt`, `fr-de`, `uz`, `en-fa`, `en-km`, `ar`, `id-ms`, `hi-mr-ur`, `tr-az`, `zh`, `silero_vad.onnx.gz`, `tinylid.bin.gz`. В iOS-репозитории они видны через сабмодуль `third-party/tinyasr/tinyasr/models/` и используются только в тестах.
- **https://github.com/dkaraush/tinylid** — `tinylid.bin.gz` (3.87 МБ) в корне.
- Демо в браузере (WASM): https://dkaraush.github.io/tinyasr/web/

## 3. Что важно для вашего клиента

1. **Лицензии.** tinyasr (код *и* файлы моделей) — **GPL-3.0-or-later**. Фраза в коммите Telegram «GPL нас не связывает, это наш код» относится только к самому Telegram как к правообладателю — **на вас GPL распространяется**: ваш клиент должен быть под GPL-3.0-совместимой лицензией с открытым исходным кодом (сами Telegram-клиенты — GPLv2, а GPLv2-only с GPLv3 несовместима; смотрите лицензию своего форка). У tinylid **лицензии нет вообще** — формально это «все права защищены»; прежде чем встраивать, лучше спросить автора или найти замену (например, взять определение языка от Whisper-tiny).
2. **Самый простой путь на Android** — взять из Telegram-Android `jni/tinyasr_jni.c`, `jni/tinylid_jni.c`, `prebuild/build_tinyasr.sh`/`build_tinylid.sh` и пакет `ui/Dictation/` как образец (это GPLv2-код Telegram — та же оговорка про лицензию).
3. **Модели:** сначала пробуйте `messages.getTranscriptionModels` (так модели будут обновляться вместе с Telegram); если для вашего api_id список пустой — запасной вариант с файлами из GitHub-репозитория tinyasr (тогда `version` надо сверять с `tinyasr_version()` вашей сборки самостоятельно).
4. **Резерв:** пока пак качается, iOS использует системный `SpeechAnalyzer`/`SFSpeechRecognizer`, а потом незаметно переключается на tinyasr, переиграв буфер. На Android аналогичную роль может играть `SpeechRecognizer` с `EXTRA_PREFER_OFFLINE`.
