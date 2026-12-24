# Changelog

## [3.0.0](https://github.com/Sergeydigl3/zapret-discord-youtube-rust/compare/zapret-rust-v2.4.0...zapret-rust-v3.0.0) (2026-12-24)


### ⚠ BREAKING CHANGES

* add basic CI for release and PR checks

### 🚀 Новые функции

* add basic CI for release and PR checks ([f54a7c6](https://github.com/Sergeydigl3/zapret-discord-youtube-rust/commit/f54a7c6ef6a0a402fff625ed90d7a80577897a30))
* add discord app fixer ([f795cb9](https://github.com/Sergeydigl3/zapret-discord-youtube-rust/commit/f795cb97e820d58f0844d17c9e475029ef7f327b))
* add mouse support ([430cc58](https://github.com/Sergeydigl3/zapret-discord-youtube-rust/commit/430cc582be09e68ec9523702018b7d5c53d2c4b5))
* add router mode ([370ff4c](https://github.com/Sergeydigl3/zapret-discord-youtube-rust/commit/370ff4c4e7cde112b0b67871e9ba26649850588e))
* add support v2 youtube-ws ([36c143d](https://github.com/Sergeydigl3/zapret-discord-youtube-rust/commit/36c143d8c87592bc8261584cf6f79227c81ac573))
* **autotune:** автоматически сбрасывать TTL в auto перед проверкой и восстанавливать пользовательский TTL ([7f3dc59](https://github.com/Sergeydigl3/zapret-discord-youtube-rust/commit/7f3dc59dafdd3186b18569bfc33209bfd88c8eb1))
* **autotune:** добавить возможность экстренной остановки автотюнинга по клавишам 'q' и Esc ([9e254ae](https://github.com/Sergeydigl3/zapret-discord-youtube-rust/commit/9e254aea7b62bf7e463eb33a364508f1501f776e))
* **autotune:** статусы проверок и Alt-Svc discovery для QUIC ([bac7795](https://github.com/Sergeydigl3/zapret-discord-youtube-rust/commit/bac7795f46dbce4babee4d591c5e09b596143e76))
* CLI-флаги для всех действий и понятные описания ([f77fd88](https://github.com/Sergeydigl3/zapret-discord-youtube-rust/commit/f77fd88d1a43743c76fce3ce22ba143a27070b63))
* nqws2 support ([586b001](https://github.com/Sergeydigl3/zapret-discord-youtube-rust/commit/586b00146834de40b8ae6013444840148d90706c))
* **strategy:** добавить кастомные стратегии ([78d9a3a](https://github.com/Sergeydigl3/zapret-discord-youtube-rust/commit/78d9a3ac5d4200628bfc6b16d72b42bb7553d8f3))
* **tui:** add vim motion keys for menu navigation ([#35](https://github.com/Sergeydigl3/zapret-discord-youtube-rust/issues/35)) ([2aaae4b](https://github.com/Sergeydigl3/zapret-discord-youtube-rust/commit/2aaae4bc7080e1f3cb3a99b0c1414cb9c04c6f0c))
* автотюн на реальных QUIC-пакетах, подбор DPI TTL и редактируемые списки доменов ([c44d5a4](https://github.com/Sergeydigl3/zapret-discord-youtube-rust/commit/c44d5a4bdfed81c5db44feba909309e956a2113c))


### 🐛 Исправления ошибок

* **autotune:** resolve strategies through strategy::resolve ([c6aeeaa](https://github.com/Sergeydigl3/zapret-discord-youtube-rust/commit/c6aeeaadd028327bb070855012c0ee9676e15c8f))
* **autotune:** исправить точный расчёт прогресса тестирования стратегий ([93b9aa1](https://github.com/Sergeydigl3/zapret-discord-youtube-rust/commit/93b9aa1dd8bb486a74da6e77b5186bd7d4b2eefe))
* **autotune:** расчитывать общее число запросов заранее и добавить таймер выполнения ([c87feca](https://github.com/Sergeydigl3/zapret-discord-youtube-rust/commit/c87fecade62e813bbd341eb14086e5ad590d8c0f))
* **autotune:** сохранять и выводить итоговое время выполнения в отчёт результатов ([dd01d0a](https://github.com/Sergeydigl3/zapret-discord-youtube-rust/commit/dd01d0a126228f56eabb0aeb5e41932d2a417ffc))
* cahce path for root available ([3919783](https://github.com/Sergeydigl3/zapret-discord-youtube-rust/commit/39197835ad61bf9fa7f40426f686fb8377109a92))
* change cache folder ([f0ecf4a](https://github.com/Sergeydigl3/zapret-discord-youtube-rust/commit/f0ecf4a3488d997c6c48f9765b5a0454fd05281d))
* checkstyle ([e8b3e00](https://github.com/Sergeydigl3/zapret-discord-youtube-rust/commit/e8b3e0044c42f8d36200c66ee8cbbd0c4757526c))
* **config:** исправить дефолтный фейк GameFilter UDP ([62d2f25](https://github.com/Sergeydigl3/zapret-discord-youtube-rust/commit/62d2f254bc9cc88bd0961ef4a41fbbaff7c5958a))
* **core:** hide deps under platform selector ([40c4a8b](https://github.com/Sergeydigl3/zapret-discord-youtube-rust/commit/40c4a8b5b5d41ed1141c0fea76f46d2fbfddc3e0))
* **gamefilter:** Фикс заменение портов геймфильтра на неправильные ([6cff785](https://github.com/Sergeydigl3/zapret-discord-youtube-rust/commit/6cff78517a44e8059d11d0b0a618e99cb3c8838f))
* **runner:** убрать вызов setcap на Windows ([6f09b14](https://github.com/Sergeydigl3/zapret-discord-youtube-rust/commit/6f09b14c9077f0179b5b4bccc09b9e94b57028a8))
* show correct app version ([eef042f](https://github.com/Sergeydigl3/zapret-discord-youtube-rust/commit/eef042f339a492aefa252be1096e78e88eb1bdc4))
* ttl flags works ([067da2a](https://github.com/Sergeydigl3/zapret-discord-youtube-rust/commit/067da2ab0a3e4ca439e7326eb07253a0a381eb70))
* **tui:** release the mouse while an external program runs ([7d5f6d5](https://github.com/Sergeydigl3/zapret-discord-youtube-rust/commit/7d5f6d5f129d4c549b56dfa37b05f398ccf2c773))
* **tui:** исправление неотзывчивого ввода в nano при редактировании листов ([5915109](https://github.com/Sergeydigl3/zapret-discord-youtube-rust/commit/59151098f942d574d6018a49b4a5bb0eef7dde18))
* **tui:** убрать лишнюю букву при входе в подменю ([afe1b6c](https://github.com/Sergeydigl3/zapret-discord-youtube-rust/commit/afe1b6cfa57093b4539ab2b99130b39eb57d225a))
* **windows:** TUI в Windows Terminal, цветные эмодзи и UTF-8 ([76540dc](https://github.com/Sergeydigl3/zapret-discord-youtube-rust/commit/76540dcc38ffde5b7ef6a1526ac5cbdd3265b963))
* фиксированный TTL переопределяет параметры ttl/autottl из стратегии ([df99b16](https://github.com/Sergeydigl3/zapret-discord-youtube-rust/commit/df99b169993099647b9b81d5ebb5e4492116b6eb))


### ⚡ Улучшения производительности

* **autotune:** добавить мгновенное прерывание процессов curl и подпотоков при нажатии q/Esc ([e1c9065](https://github.com/Sergeydigl3/zapret-discord-youtube-rust/commit/e1c9065fdbd40933c1c70091df1d244010e7727d))
* **autotune:** заменить вызовы внешнего curl на нативные сетевые запросы ureq ([ef72523](https://github.com/Sergeydigl3/zapret-discord-youtube-rust/commit/ef72523b2b5b8796a2ec4d5eb77b63912e0fc2a6))
* **autotune:** использовать scoped threads в std::thread::scope и наладить максимальный профиль сборки release ([803164b](https://github.com/Sergeydigl3/zapret-discord-youtube-rust/commit/803164bdd9c318a462e9feac1d2099924643de60))
* **strategy:** использовать OnceLock для кэширования регулярных выражений и уменьшить задержки старта процессов ([a512591](https://github.com/Sergeydigl3/zapret-discord-youtube-rust/commit/a5125913ee690ef114cf2ab36d652bce7b15e19e))
* интегрировать DNS-кэш в TCP-подключения, включить пул соединений HTTP и максимальные настройки релизного профиля ([8ed9093](https://github.com/Sergeydigl3/zapret-discord-youtube-rust/commit/8ed9093f47b4d6e050c829767af0970a9aa49aa7))


### ♻️ Рефакторинг кода

* **autotune:** move the probing and check modules under autotune ([15a929e](https://github.com/Sergeydigl3/zapret-discord-youtube-rust/commit/15a929e7a680ddd1f0ee6730791416e11fe4b5fb))
* **autotune:** разбить монолитный модуль на подмодули и добавить кэширование DNS ([b6cb1d6](https://github.com/Sergeydigl3/zapret-discord-youtube-rust/commit/b6cb1d66fd528572157f8adec02f456782b5db32))
* **core:** extract the downloader into zapret-fetch ([30470c7](https://github.com/Sergeydigl3/zapret-discord-youtube-rust/commit/30470c733a8c4820e9f544290d5c893c5ea88215))
* **core:** make the runner take a LaunchPlan instead of a strategy name ([872af09](https://github.com/Sergeydigl3/zapret-discord-youtube-rust/commit/872af092a0eca4cff6e58ac568555b6723ff7e35))
* **core:** process management handling ([bd74a01](https://github.com/Sergeydigl3/zapret-discord-youtube-rust/commit/bd74a01cd0d2f645dfd7370f426aa73aa570292b))
* move the framing into zapret-wrapper ([829b57b](https://github.com/Sergeydigl3/zapret-discord-youtube-rust/commit/829b57b486c51c424d13a870542031cd8c28f16f))
* no-brain-weekend-ai refactor ([d086de4](https://github.com/Sergeydigl3/zapret-discord-youtube-rust/commit/d086de408b8c56b0ea3a57c5c380b6e97def83d2))
* split the codebase into zapret-core and zapret-tui crates ([3cae5cb](https://github.com/Sergeydigl3/zapret-discord-youtube-rust/commit/3cae5cb772bf66516573b18a7b1ad3f8e2c5ba14))
* use native uid check ([c789650](https://github.com/Sergeydigl3/zapret-discord-youtube-rust/commit/c7896502054ce0717c260b7fce5d6f494cd57f74))
* разбить CLI на группы и убрать проверки блокировок ([0175b4d](https://github.com/Sergeydigl3/zapret-discord-youtube-rust/commit/0175b4d3516b3d840275ccb7953ff8b21b127b7a))
* упростить код без изменения поведения ([26e2830](https://github.com/Sergeydigl3/zapret-discord-youtube-rust/commit/26e28305b010625422f20fdca3091593f211e6bb))


### 📝 Документация

* add NixOS module usage documentation to README ([bde98cd](https://github.com/Sergeydigl3/zapret-discord-youtube-rust/commit/bde98cdb385f132aaf716dbddf0542ae059e917f))
* document nix flake installation and dev-shell ([1dd4685](https://github.com/Sergeydigl3/zapret-discord-youtube-rust/commit/1dd46856f78d7cd940f963310b8770bb73774173))
* **readme:** убрать фразу про перебор стратегий ([66ff6c0](https://github.com/Sergeydigl3/zapret-discord-youtube-rust/commit/66ff6c0fd62ed522410a47a06fe33688fe83e9f2))
* rewrite the package map for the five-crate split ([e87a5e7](https://github.com/Sergeydigl3/zapret-discord-youtube-rust/commit/e87a5e73b1a610fe46e1d9f553a15da5c834df09))
* обновить README под новые возможности ([c822bea](https://github.com/Sergeydigl3/zapret-discord-youtube-rust/commit/c822bea485edc9e0e0d558cba358c835af7fd205))
* обновить README с информацией об экстренной остановке по q/Esc, авто-сбросе TTL и таймере ([4cbb0b8](https://github.com/Sergeydigl3/zapret-discord-youtube-rust/commit/4cbb0b8c6a211e4cc2385440bee8fa3f0ef3984f))


### 🔧 Обслуживание и зависимости

* add background service support for NixOS ([0847893](https://github.com/Sergeydigl3/zapret-discord-youtube-rust/commit/084789359e8967a6c0e1397c9aa74efc1510f0b2))
* add nix flake ([10cde3f](https://github.com/Sergeydigl3/zapret-discord-youtube-rust/commit/10cde3fae60b43140bd194d2bd5534a29bf57b33))
* **custom-strategies:** обновление кастомных стратегий под страндарт flowseal ([af40a34](https://github.com/Sergeydigl3/zapret-discord-youtube-rust/commit/af40a342da7312c1729a36d1a228c8766b24358e))
* enable check-style on PR ([48d96aa](https://github.com/Sergeydigl3/zapret-discord-youtube-rust/commit/48d96aa82055253975f120c3d6bb46a79492dff4))
* **master:** release zapret-rust 1.0.0 ([25a8b63](https://github.com/Sergeydigl3/zapret-discord-youtube-rust/commit/25a8b63a24088fb57ad5ee94f35ee546595125e0))
* **master:** release zapret-rust 1.1.0 ([f44188d](https://github.com/Sergeydigl3/zapret-discord-youtube-rust/commit/f44188d1b101a582f2ed951a163cf0aa6abbb05d))
* **master:** release zapret-rust 2.0.0 ([ac03d67](https://github.com/Sergeydigl3/zapret-discord-youtube-rust/commit/ac03d67ff9c12968765d92e67765cb1a2c386d89))
* **master:** release zapret-rust 2.1.0 ([413ee34](https://github.com/Sergeydigl3/zapret-discord-youtube-rust/commit/413ee34021590af994fb5b23734eed65489cfc63))
* **master:** release zapret-rust 2.2.0 ([3878910](https://github.com/Sergeydigl3/zapret-discord-youtube-rust/commit/38789107933e785eaead3d08e95db9fe400cf380))
* **master:** release zapret-rust 2.3.0 ([#51](https://github.com/Sergeydigl3/zapret-discord-youtube-rust/issues/51)) ([f996f23](https://github.com/Sergeydigl3/zapret-discord-youtube-rust/commit/f996f23ec0f7c10898272c118ccb10a5a41d87d0))
* **master:** release zapret-rust 2.4.0 ([#57](https://github.com/Sergeydigl3/zapret-discord-youtube-rust/issues/57)) ([516a8ae](https://github.com/Sergeydigl3/zapret-discord-youtube-rust/commit/516a8aed2012a2135cd01277aa498ed4a49ac021))
* tmp remove later ([670a3cc](https://github.com/Sergeydigl3/zapret-discord-youtube-rust/commit/670a3ccf7b29e9d2139288af5599ae56705a3c9e))
* update default 2.0.0-rc to 2.0.0 ([4a8b5e0](https://github.com/Sergeydigl3/zapret-discord-youtube-rust/commit/4a8b5e0c9d6f7cdf21ac926c5d4690cf04b339ae))

## [2.4.0](https://github.com/Sergeydigl3/zapret-discord-youtube-rust/compare/zapret-rust-v2.3.0...zapret-rust-v2.4.0) (2026-12-24)


### 🚀 Новые функции

* add support v2 youtube-ws ([36c143d](https://github.com/Sergeydigl3/zapret-discord-youtube-rust/commit/36c143d8c87592bc8261584cf6f79227c81ac573))


### 🐛 Исправления ошибок

* show correct app version ([eef042f](https://github.com/Sergeydigl3/zapret-discord-youtube-rust/commit/eef042f339a492aefa252be1096e78e88eb1bdc4))

## [2.3.0](https://github.com/Sergeydigl3/zapret-discord-youtube-rust/compare/zapret-rust-v2.2.0...zapret-rust-v2.3.0) (2026-12-05)


### 🚀 Новые функции

* add discord app fixer ([f795cb9](https://github.com/Sergeydigl3/zapret-discord-youtube-rust/commit/f795cb97e820d58f0844d17c9e475029ef7f327b))
* **autotune:** статусы проверок и Alt-Svc discovery для QUIC ([bac7795](https://github.com/Sergeydigl3/zapret-discord-youtube-rust/commit/bac7795f46dbce4babee4d591c5e09b596143e76))
* CLI-флаги для всех действий и понятные описания ([f77fd88](https://github.com/Sergeydigl3/zapret-discord-youtube-rust/commit/f77fd88d1a43743c76fce3ce22ba143a27070b63))
* nqws2 support ([586b001](https://github.com/Sergeydigl3/zapret-discord-youtube-rust/commit/586b00146834de40b8ae6013444840148d90706c))


### 🐛 Исправления ошибок

* cahce path for root available ([3919783](https://github.com/Sergeydigl3/zapret-discord-youtube-rust/commit/39197835ad61bf9fa7f40426f686fb8377109a92))
* change cache folder ([f0ecf4a](https://github.com/Sergeydigl3/zapret-discord-youtube-rust/commit/f0ecf4a3488d997c6c48f9765b5a0454fd05281d))
* checkstyle ([e8b3e00](https://github.com/Sergeydigl3/zapret-discord-youtube-rust/commit/e8b3e0044c42f8d36200c66ee8cbbd0c4757526c))
* **tui:** release the mouse while an external program runs ([7d5f6d5](https://github.com/Sergeydigl3/zapret-discord-youtube-rust/commit/7d5f6d5f129d4c549b56dfa37b05f398ccf2c773))
* **tui:** убрать лишнюю букву при входе в подменю ([afe1b6c](https://github.com/Sergeydigl3/zapret-discord-youtube-rust/commit/afe1b6cfa57093b4539ab2b99130b39eb57d225a))


### ♻️ Рефакторинг кода

* no-brain-weekend-ai refactor ([d086de4](https://github.com/Sergeydigl3/zapret-discord-youtube-rust/commit/d086de408b8c56b0ea3a57c5c380b6e97def83d2))
* разбить CLI на группы и убрать проверки блокировок ([0175b4d](https://github.com/Sergeydigl3/zapret-discord-youtube-rust/commit/0175b4d3516b3d840275ccb7953ff8b21b127b7a))
* упростить код без изменения поведения ([26e2830](https://github.com/Sergeydigl3/zapret-discord-youtube-rust/commit/26e28305b010625422f20fdca3091593f211e6bb))


### 📝 Документация

* **readme:** убрать фразу про перебор стратегий ([66ff6c0](https://github.com/Sergeydigl3/zapret-discord-youtube-rust/commit/66ff6c0fd62ed522410a47a06fe33688fe83e9f2))


### 🔧 Обслуживание и зависимости

* update default 2.0.0-rc to 2.0.0 ([4a8b5e0](https://github.com/Sergeydigl3/zapret-discord-youtube-rust/commit/4a8b5e0c9d6f7cdf21ac926c5d4690cf04b339ae))

## [2.2.0](https://github.com/Sergeydigl3/zapret-discord-youtube-rust/compare/zapret-rust-v2.1.0...zapret-rust-v2.2.0) (2026-09-30)


### 🚀 Новые функции

* add mouse support ([430cc58](https://github.com/Sergeydigl3/zapret-discord-youtube-rust/commit/430cc582be09e68ec9523702018b7d5c53d2c4b5))
* add router mode ([370ff4c](https://github.com/Sergeydigl3/zapret-discord-youtube-rust/commit/370ff4c4e7cde112b0b67871e9ba26649850588e))


### 🐛 Исправления ошибок

* **autotune:** resolve strategies through strategy::resolve ([c6aeeaa](https://github.com/Sergeydigl3/zapret-discord-youtube-rust/commit/c6aeeaadd028327bb070855012c0ee9676e15c8f))
* **config:** исправить дефолтный фейк GameFilter UDP ([62d2f25](https://github.com/Sergeydigl3/zapret-discord-youtube-rust/commit/62d2f254bc9cc88bd0961ef4a41fbbaff7c5958a))
* **core:** hide deps under platform selector ([40c4a8b](https://github.com/Sergeydigl3/zapret-discord-youtube-rust/commit/40c4a8b5b5d41ed1141c0fea76f46d2fbfddc3e0))
* ttl flags works ([067da2a](https://github.com/Sergeydigl3/zapret-discord-youtube-rust/commit/067da2ab0a3e4ca439e7326eb07253a0a381eb70))
* **windows:** TUI в Windows Terminal, цветные эмодзи и UTF-8 ([76540dc](https://github.com/Sergeydigl3/zapret-discord-youtube-rust/commit/76540dcc38ffde5b7ef6a1526ac5cbdd3265b963))


### ♻️ Рефакторинг кода

* **autotune:** move the probing and check modules under autotune ([15a929e](https://github.com/Sergeydigl3/zapret-discord-youtube-rust/commit/15a929e7a680ddd1f0ee6730791416e11fe4b5fb))
* **core:** extract the downloader into zapret-fetch ([30470c7](https://github.com/Sergeydigl3/zapret-discord-youtube-rust/commit/30470c733a8c4820e9f544290d5c893c5ea88215))
* **core:** make the runner take a LaunchPlan instead of a strategy name ([872af09](https://github.com/Sergeydigl3/zapret-discord-youtube-rust/commit/872af092a0eca4cff6e58ac568555b6723ff7e35))
* **core:** process management handling ([bd74a01](https://github.com/Sergeydigl3/zapret-discord-youtube-rust/commit/bd74a01cd0d2f645dfd7370f426aa73aa570292b))
* move the framing into zapret-wrapper ([829b57b](https://github.com/Sergeydigl3/zapret-discord-youtube-rust/commit/829b57b486c51c424d13a870542031cd8c28f16f))
* split the codebase into zapret-core and zapret-tui crates ([3cae5cb](https://github.com/Sergeydigl3/zapret-discord-youtube-rust/commit/3cae5cb772bf66516573b18a7b1ad3f8e2c5ba14))
* use native uid check ([c789650](https://github.com/Sergeydigl3/zapret-discord-youtube-rust/commit/c7896502054ce0717c260b7fce5d6f494cd57f74))


### 📝 Документация

* add NixOS module usage documentation to README ([bde98cd](https://github.com/Sergeydigl3/zapret-discord-youtube-rust/commit/bde98cdb385f132aaf716dbddf0542ae059e917f))
* rewrite the package map for the five-crate split ([e87a5e7](https://github.com/Sergeydigl3/zapret-discord-youtube-rust/commit/e87a5e73b1a610fe46e1d9f553a15da5c834df09))


### 🔧 Обслуживание и зависимости

* add background service support for NixOS ([0847893](https://github.com/Sergeydigl3/zapret-discord-youtube-rust/commit/084789359e8967a6c0e1397c9aa74efc1510f0b2))
* tmp remove later ([670a3cc](https://github.com/Sergeydigl3/zapret-discord-youtube-rust/commit/670a3ccf7b29e9d2139288af5599ae56705a3c9e))

## [2.1.0](https://github.com/Sergeydigl3/zapret-discord-youtube-rust/compare/zapret-rust-v2.0.0...zapret-rust-v2.1.0) (2026-09-01)


### 🚀 Новые функции

* **strategy:** добавить кастомные стратегии ([78d9a3a](https://github.com/Sergeydigl3/zapret-discord-youtube-rust/commit/78d9a3ac5d4200628bfc6b16d72b42bb7553d8f3))


### 🐛 Исправления ошибок

* **gamefilter:** Фикс заменение портов геймфильтра на неправильные ([6cff785](https://github.com/Sergeydigl3/zapret-discord-youtube-rust/commit/6cff78517a44e8059d11d0b0a618e99cb3c8838f))
* **tui:** исправление неотзывчивого ввода в nano при редактировании листов ([5915109](https://github.com/Sergeydigl3/zapret-discord-youtube-rust/commit/59151098f942d574d6018a49b4a5bb0eef7dde18))


### 🔧 Обслуживание и зависимости

* **custom-strategies:** обновление кастомных стратегий под страндарт flowseal ([af40a34](https://github.com/Sergeydigl3/zapret-discord-youtube-rust/commit/af40a342da7312c1729a36d1a228c8766b24358e))

## [2.0.0](https://github.com/Sergeydigl3/zapret-discord-youtube-rust/compare/zapret-rust-v1.1.0...zapret-rust-v2.0.0) (2026-08-10)


### ⚠ BREAKING CHANGES

* add basic CI for release and PR checks

### 🚀 Новые функции

* add basic CI for release and PR checks ([f54a7c6](https://github.com/Sergeydigl3/zapret-discord-youtube-rust/commit/f54a7c6ef6a0a402fff625ed90d7a80577897a30))
* **autotune:** автоматически сбрасывать TTL в auto перед проверкой и восстанавливать пользовательский TTL ([7f3dc59](https://github.com/Sergeydigl3/zapret-discord-youtube-rust/commit/7f3dc59dafdd3186b18569bfc33209bfd88c8eb1))
* **autotune:** добавить возможность экстренной остановки автотюнинга по клавишам 'q' и Esc ([9e254ae](https://github.com/Sergeydigl3/zapret-discord-youtube-rust/commit/9e254aea7b62bf7e463eb33a364508f1501f776e))
* **tui:** add vim motion keys for menu navigation ([#35](https://github.com/Sergeydigl3/zapret-discord-youtube-rust/issues/35)) ([2aaae4b](https://github.com/Sergeydigl3/zapret-discord-youtube-rust/commit/2aaae4bc7080e1f3cb3a99b0c1414cb9c04c6f0c))
* автотюн на реальных QUIC-пакетах, подбор DPI TTL и редактируемые списки доменов ([c44d5a4](https://github.com/Sergeydigl3/zapret-discord-youtube-rust/commit/c44d5a4bdfed81c5db44feba909309e956a2113c))


### 🐛 Исправления ошибок

* **autotune:** исправить точный расчёт прогресса тестирования стратегий ([93b9aa1](https://github.com/Sergeydigl3/zapret-discord-youtube-rust/commit/93b9aa1dd8bb486a74da6e77b5186bd7d4b2eefe))
* **autotune:** расчитывать общее число запросов заранее и добавить таймер выполнения ([c87feca](https://github.com/Sergeydigl3/zapret-discord-youtube-rust/commit/c87fecade62e813bbd341eb14086e5ad590d8c0f))
* **autotune:** сохранять и выводить итоговое время выполнения в отчёт результатов ([dd01d0a](https://github.com/Sergeydigl3/zapret-discord-youtube-rust/commit/dd01d0a126228f56eabb0aeb5e41932d2a417ffc))
* **runner:** убрать вызов setcap на Windows ([6f09b14](https://github.com/Sergeydigl3/zapret-discord-youtube-rust/commit/6f09b14c9077f0179b5b4bccc09b9e94b57028a8))
* фиксированный TTL переопределяет параметры ttl/autottl из стратегии ([df99b16](https://github.com/Sergeydigl3/zapret-discord-youtube-rust/commit/df99b169993099647b9b81d5ebb5e4492116b6eb))


### ⚡ Улучшения производительности

* **autotune:** добавить мгновенное прерывание процессов curl и подпотоков при нажатии q/Esc ([e1c9065](https://github.com/Sergeydigl3/zapret-discord-youtube-rust/commit/e1c9065fdbd40933c1c70091df1d244010e7727d))
* **autotune:** заменить вызовы внешнего curl на нативные сетевые запросы ureq ([ef72523](https://github.com/Sergeydigl3/zapret-discord-youtube-rust/commit/ef72523b2b5b8796a2ec4d5eb77b63912e0fc2a6))
* **autotune:** использовать scoped threads в std::thread::scope и наладить максимальный профиль сборки release ([803164b](https://github.com/Sergeydigl3/zapret-discord-youtube-rust/commit/803164bdd9c318a462e9feac1d2099924643de60))
* **strategy:** использовать OnceLock для кэширования регулярных выражений и уменьшить задержки старта процессов ([a512591](https://github.com/Sergeydigl3/zapret-discord-youtube-rust/commit/a5125913ee690ef114cf2ab36d652bce7b15e19e))
* интегрировать DNS-кэш в TCP-подключения, включить пул соединений HTTP и максимальные настройки релизного профиля ([8ed9093](https://github.com/Sergeydigl3/zapret-discord-youtube-rust/commit/8ed9093f47b4d6e050c829767af0970a9aa49aa7))


### ♻️ Рефакторинг кода

* **autotune:** разбить монолитный модуль на подмодули и добавить кэширование DNS ([b6cb1d6](https://github.com/Sergeydigl3/zapret-discord-youtube-rust/commit/b6cb1d66fd528572157f8adec02f456782b5db32))


### 📝 Документация

* document nix flake installation and dev-shell ([1dd4685](https://github.com/Sergeydigl3/zapret-discord-youtube-rust/commit/1dd46856f78d7cd940f963310b8770bb73774173))
* обновить README под новые возможности ([c822bea](https://github.com/Sergeydigl3/zapret-discord-youtube-rust/commit/c822bea485edc9e0e0d558cba358c835af7fd205))
* обновить README с информацией об экстренной остановке по q/Esc, авто-сбросе TTL и таймере ([4cbb0b8](https://github.com/Sergeydigl3/zapret-discord-youtube-rust/commit/4cbb0b8c6a211e4cc2385440bee8fa3f0ef3984f))


### 🔧 Обслуживание и зависимости

* add nix flake ([10cde3f](https://github.com/Sergeydigl3/zapret-discord-youtube-rust/commit/10cde3fae60b43140bd194d2bd5534a29bf57b33))
* enable check-style on PR ([48d96aa](https://github.com/Sergeydigl3/zapret-discord-youtube-rust/commit/48d96aa82055253975f120c3d6bb46a79492dff4))
* **master:** release zapret-rust 1.0.0 ([25a8b63](https://github.com/Sergeydigl3/zapret-discord-youtube-rust/commit/25a8b63a24088fb57ad5ee94f35ee546595125e0))
* **master:** release zapret-rust 1.1.0 ([f44188d](https://github.com/Sergeydigl3/zapret-discord-youtube-rust/commit/f44188d1b101a582f2ed951a163cf0aa6abbb05d))

## [1.1.0](https://github.com/Sergeydigl3/zapret-discord-youtube-rust/compare/zapret-rust-v1.0.0...zapret-rust-v1.1.0) (2026-08-09)


### 🚀 Новые функции

* **autotune:** автоматически сбрасывать TTL в auto перед проверкой и восстанавливать пользовательский TTL ([7f3dc59](https://github.com/Sergeydigl3/zapret-discord-youtube-rust/commit/7f3dc59dafdd3186b18569bfc33209bfd88c8eb1))
* **autotune:** добавить возможность экстренной остановки автотюнинга по клавишам 'q' и Esc ([9e254ae](https://github.com/Sergeydigl3/zapret-discord-youtube-rust/commit/9e254aea7b62bf7e463eb33a364508f1501f776e))
* **tui:** add vim motion keys for menu navigation ([#35](https://github.com/Sergeydigl3/zapret-discord-youtube-rust/issues/35)) ([2aaae4b](https://github.com/Sergeydigl3/zapret-discord-youtube-rust/commit/2aaae4bc7080e1f3cb3a99b0c1414cb9c04c6f0c))
* автотюн на реальных QUIC-пакетах, подбор DPI TTL и редактируемые списки доменов ([c44d5a4](https://github.com/Sergeydigl3/zapret-discord-youtube-rust/commit/c44d5a4bdfed81c5db44feba909309e956a2113c))


### 🐛 Исправления ошибок

* **autotune:** исправить точный расчёт прогресса тестирования стратегий ([93b9aa1](https://github.com/Sergeydigl3/zapret-discord-youtube-rust/commit/93b9aa1dd8bb486a74da6e77b5186bd7d4b2eefe))
* **autotune:** расчитывать общее число запросов заранее и добавить таймер выполнения ([c87feca](https://github.com/Sergeydigl3/zapret-discord-youtube-rust/commit/c87fecade62e813bbd341eb14086e5ad590d8c0f))
* **autotune:** сохранять и выводить итоговое время выполнения в отчёт результатов ([dd01d0a](https://github.com/Sergeydigl3/zapret-discord-youtube-rust/commit/dd01d0a126228f56eabb0aeb5e41932d2a417ffc))
* **runner:** убрать вызов setcap на Windows ([6f09b14](https://github.com/Sergeydigl3/zapret-discord-youtube-rust/commit/6f09b14c9077f0179b5b4bccc09b9e94b57028a8))
* фиксированный TTL переопределяет параметры ttl/autottl из стратегии ([df99b16](https://github.com/Sergeydigl3/zapret-discord-youtube-rust/commit/df99b169993099647b9b81d5ebb5e4492116b6eb))


### ⚡ Улучшения производительности

* **autotune:** добавить мгновенное прерывание процессов curl и подпотоков при нажатии q/Esc ([e1c9065](https://github.com/Sergeydigl3/zapret-discord-youtube-rust/commit/e1c9065fdbd40933c1c70091df1d244010e7727d))
* **autotune:** заменить вызовы внешнего curl на нативные сетевые запросы ureq ([ef72523](https://github.com/Sergeydigl3/zapret-discord-youtube-rust/commit/ef72523b2b5b8796a2ec4d5eb77b63912e0fc2a6))
* **autotune:** использовать scoped threads в std::thread::scope и наладить максимальный профиль сборки release ([803164b](https://github.com/Sergeydigl3/zapret-discord-youtube-rust/commit/803164bdd9c318a462e9feac1d2099924643de60))
* **strategy:** использовать OnceLock для кэширования регулярных выражений и уменьшить задержки старта процессов ([a512591](https://github.com/Sergeydigl3/zapret-discord-youtube-rust/commit/a5125913ee690ef114cf2ab36d652bce7b15e19e))
* интегрировать DNS-кэш в TCP-подключения, включить пул соединений HTTP и максимальные настройки релизного профиля ([8ed9093](https://github.com/Sergeydigl3/zapret-discord-youtube-rust/commit/8ed9093f47b4d6e050c829767af0970a9aa49aa7))


### ♻️ Рефакторинг кода

* **autotune:** разбить монолитный модуль на подмодули и добавить кэширование DNS ([b6cb1d6](https://github.com/Sergeydigl3/zapret-discord-youtube-rust/commit/b6cb1d66fd528572157f8adec02f456782b5db32))


### 📝 Документация

* document nix flake installation and dev-shell ([1dd4685](https://github.com/Sergeydigl3/zapret-discord-youtube-rust/commit/1dd46856f78d7cd940f963310b8770bb73774173))
* обновить README под новые возможности ([c822bea](https://github.com/Sergeydigl3/zapret-discord-youtube-rust/commit/c822bea485edc9e0e0d558cba358c835af7fd205))
* обновить README с информацией об экстренной остановке по q/Esc, авто-сбросе TTL и таймере ([4cbb0b8](https://github.com/Sergeydigl3/zapret-discord-youtube-rust/commit/4cbb0b8c6a211e4cc2385440bee8fa3f0ef3984f))


### 🔧 Обслуживание и зависимости

* add nix flake ([10cde3f](https://github.com/Sergeydigl3/zapret-discord-youtube-rust/commit/10cde3fae60b43140bd194d2bd5534a29bf57b33))
* enable check-style on PR ([48d96aa](https://github.com/Sergeydigl3/zapret-discord-youtube-rust/commit/48d96aa82055253975f120c3d6bb46a79492dff4))

## [1.0.0](https://github.com/Sergeydigl3/zapret-discord-youtube-rust/compare/zapret-rust-v0.1.0...zapret-rust-v1.0.0) (2026-07-30)


### ⚠ BREAKING CHANGES

* add basic CI for release and PR checks

### 🚀 Новые функции

* add basic CI for release and PR checks ([f54a7c6](https://github.com/Sergeydigl3/zapret-discord-youtube-rust/commit/f54a7c6ef6a0a402fff625ed90d7a80577897a30))
