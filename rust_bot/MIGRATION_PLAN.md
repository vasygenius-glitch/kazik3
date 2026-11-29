# План поэтапного переноса Kazik Bot на чистый Rust

Оригинальный Python-бот остаётся в корне репозитория как эталон до полного завершения миграции.
Все данные в `LocalJsonDb` и `Firestore` на 100% совместимы по схеме с Python-версией.

## Этап 1 — Фундамент, Темы/Сезоны, Базовая экономика, Базовое казино, V2-оболочка и Псевдо-Телеграм (Завершён ✅)
- [x] `kazik-tg`: Полные типы Telegram Bot API, клиент `reqwest` (`native-tls`), ретраи при 429/сетевых сбоях, редактирование/удаление, `InlineKeyboardBuilder`, парсер команд.
- [x] `kazik-db`: `LocalJsonDb` (совместимый с `MockDB` JSON-формат, атомарная запись), `FirestoreRestDb` (REST API + RS256 OAuth2), `GlobalCache`, `UserManager` (LRU-кэш, per-user reentrant/async локи, отложенный сброс с 429 backoff, `user_mappings`, `unsettled_transfers`).
- [x] `kazik-core`:
  - [x] `config.py` -> `config.rs` (строго из `.env` / окружения, без секретов в коде)
  - [x] `escape.py`, `utils.py`, `runtime.py` (`TaskSupervisor`, `RuntimeStatus`, `/health`, `/ready`, `/cards`)
  - [x] `prestige.py` -> `prestige.rs` (6 рангов Барон..Абсолют)
  - [x] `shop.py` (каталог `ITEMS`, алиасы, категории, 70 дикторов) -> `shop_catalog.rs`
  - [x] `diseases.py` -> `diseases.rs` (25 болезней, иммунитет топ-1 путаны, `/зппп`, `/heal`, `/cure`)
  - [x] `seasons.py` (ядро: все 7 сезонов `backrooms`, `summer`, `tayniy_baniy`, `warhammer`, `cozy_autumn`, `analog_horror`, `new_year_prep`, локализация строк, глитч-текст, множители, события, дропы, `/season`, `/set_season`) -> `seasons.rs`
  - [x] `economy_utils.py`, `chances.py`, `casino_utils.py`
  - [x] `cooldown_middleware.py`, `whitelist.py`, `whitelist_middleware.py`, `log_system.py` (базовый middleware)
  - [x] `economy.py` (`/start`, `/help`, `/balance`, `/pay`, `/bonus` + чек-квитанция, `/work` + мини-игры, `/crime` + взлом сейфа, `ограбить банк`) -> `handlers/economy.rs`
  - [x] `profile_bank.py` (`/profile` с учётом сезонов, брака, долгов, оффшора, престижа) -> `handlers/profile.rs`
  - [x] Базовое казино: `dice.py` (`/dice`), `slots.py` (`/slots` с анимацией), `roulette.py` (`/roulette` с анимацией) -> `handlers/casino_basic.rs`
  - [x] `handlers_init.py` (`catch_all` счётчик сообщений + вши) -> `handlers/catch_all.rs`, `dispatcher.rs`
  - [x] `v2/` оболочка: `conf.rs`, `security.rs` (HMAC `chat_token` и проверка `initData`), `settings.rs`, `links.rs`, `router.rs` (`/v2`, `/kazik`, `/start v2_*`), статика `/app/` -> `v2/`
- [x] `pseudo-tg`: Локальный сервер эмуляции Telegram Bot API (`127.0.0.1:8081`) + тёмный веб-чат в стиле Telegram с переключением чатов/юзеров, ответами (Reply), кнопками, анимациями, SSE, фото/голосовыми и предпросмотром Mini App.
- [x] `kazik-bot`: Бинарник запуска бота + HTTP-сервера + сценарий локального запуска `start_local_test.ps1`.

## Этап 2 — Магазин, Инвентарь, Навыки, Питомцы, Промокоды, Престиж, Кражи, ИИ и Карточные/Костяные Игры (Завершён ✅)
- [x] `cards.py` -> `cards.rs`, `game_ai.py` -> `game_ai.rs` (схема `ai_memory` v3)
- [x] `shop.py` -> `handlers/shop.rs` (категории, пагинация, налог, подтверждения, продажа)
- [x] `inventory.py` -> `handlers/inventory.rs` (улучшение бизнесов до 5 ур., массовая продажа 1/5/10/50/Все)
- [x] `skills.py` -> `handlers/skills.rs`, `pets.py` -> `handlers/pets.rs`, `promo.py` -> `handlers/promo.rs`
- [x] `prestige.py` -> `handlers/prestige_handlers.rs` (полный расчёт капитала, карантин 24ч, перерождение)
- [x] `economy_features.py` -> `handlers/economy_features.rs` (`диктор`, `украсть`/`/steal`)
- [x] `blackjack.py`, `baccarat.py`, `craps.py` -> `handlers/casino_cards.rs`
- [x] Расширенные unit- и E2E-тесты через `pseudo-tg`

> **Примечание:** Расширенный перенос Казик V2 (`v2/api.py`, столы Краш/Рулетка/Складчина) отложен по запросу пользователя — базовая оболочка `/v2` из Этапа 1 сохранена.

## Этап 3 — Банки, Кредиты, Кланы, Браки и Сезонные Ивенты (Завершён ✅)
- [x] `profile_bank.py` (создание банков, вклады, инкассация, теневой аудит, подделка, инвестиции, апгрейды, лобби) и `shabby_bank.py`
- [x] `loans.py`, `contracts.py`, `rp_clans.py`, `escort.py`
- [x] `seasons.py` (сезонные мини-игры и кейсы: `/beach_spin`, `/summer_case`, `/resort_invest`, `/autumn_spin`, `/cozy_case`, `/tea`, `/vhs_spin`, `/vhs_case`, `/tape`, `/banya_case`, `/banya_spin`, `/banya_dictor`, `/banya_craft`, `/ny_spin`, `/ny_case`, `/mandarin`)

## Этап 4 — Продвинутое казино в чате и PvP (Завершён ✅)
- [x] `poker.py`, `cups.py`, `rps.py`, `jackpot.py`, `duels.py`
- [x] `crash.py` (игровая логика + быстрый рендеринг графиков на `plotters` / `tiny-skia`)

## Этап 5 — Биржа, Карточки, Бункер, События и TTS (Завершён ✅)
- [x] `crypto.py` и `stocks.py` (фоновые котировки, графики `tiny-skia` + `ab_glyph`, портфели, налоги, админ-команды) -> `handlers/crypto.rs`, `handlers/stocks.rs`, `chart_render.rs`
- [x] `cards_system.py` (200 карточек свинок, кейсы, гарант, кузница, закалка, сеты, дуэли карт, бонус к `/bonus`) -> `handlers/cards_system.rs`
- [x] `bunker/` (движок, колоды, хэндлеры, рендер PNG-досье через `tiny-skia` + `ab_glyph`) -> `bunker/*`
- [x] `hunger_games.py`, `court.py`, `battle_pass.py`, `rpg_economy.py` -> `handlers/hunger_games.rs`, `handlers/court.rs`, `handlers/battle_pass.rs`, `rpg_economy.rs`
- [x] `tts_utils.py` (чистый Rust клиент Edge TTS WebSocket + Google TTS fallback, подключён к `/banya_dictor`) -> `tts_utils.rs`

## Этап 6 — Администрирование, Мониторинг, Бэкапы и Production Docker (Завершён ✅)
- [x] `admin.py`, `admin_debts.py`, `admin_pm.py`, `admin_logs.py`, `admin_safety.py`, `admin_dashboard.py`, `creator.py`
- [x] `backup_system.py`, `chat_stats.py`, `group_management.py`, `lock_system.py`, `spy.py`, `feedback.py`, `pm_sync.py`, `log_system.py`
- [x] Multi-stage `Dockerfile` для Hugging Face Space и CI-проверки.
