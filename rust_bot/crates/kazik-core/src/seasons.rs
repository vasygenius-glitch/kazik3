use std::sync::{Arc, OnceLock};

use kazik_db::{user_manager::now_secs, Database, GlobalCache, UserManager};
use kazik_tg::{BotClient, Message, SendMessageParams};
use rand::seq::SliceRandom;
use rand::Rng;
use regex::Regex;
use serde_json::{json, Value};

use crate::diseases::get_active_diseases;
use crate::shop_catalog::find_item;
use crate::state::AppState;

static HTML_TAG_RE: OnceLock<Regex> = OnceLock::new();

fn html_tag_regex() -> &'static Regex {
    HTML_TAG_RE.get_or_init(|| Regex::new(r"(<[^>]+>)").unwrap())
}

pub fn season_template(id: &str) -> Option<Value> {
    let tpl = match id {
        "backrooms" => json!({
            "id": "backrooms",
            "name": "СЕЗОН 1: ЗАКУЛИСЬЕ (LEVEL 0)",
            "emoji": "💊🚪🏚️",
            "description": "Вы провалились сквозь текстуры реальности.\n\n⚠️ <b>ХАРДКОР:</b> Доходы от обычной работы снижены на 30%. Но есть шанс найти Миндальную Воду или ценные артефакты!\n\n📊 <b>ВЛИЯНИЕ НА МИР:</b>\n📉 Базовый заработок: -30%\n🍀 Шанс на Миндальную Воду: 15%\n👾 Шанс встретить Сущность: 5% (Штраф)",
            "multiplier": 0.7,
            "glitch_chance": 0.1,
            "strings": {
                "tax": "📦 Утечка реальности (Налог)",
                "balance": "🔋 Энергия (Баланс)",
                "shop": "🏚️ Склад Забытых Вещей",
                "shop_biz": "🏗️ Заброшенные объекты",
                "shop_cars": "🚲 Средства побега",
                "work": "🔦 Исследование коридоров",
                "crime": "👣 Мародерство во тьме",
                "bonus": "🍶 Запас Миндальной Воды",
                "profile": "ЛИЧНОЕ ДЕЛО ВЫЖИВШЕГО",
                "bank_label": "📦 Хранилище",
                "bank_title": "🛡️ БЕЗОПАСНЫЕ ХАБЫ",
                "top_winner": "ЛУЧШИЙ ВЫЖИВШИЙ",
                "bj_start": "🎰 КАЗИНО 'ПУСТОТА'",
                "bj_win": "💎 ВЫБРОС ЭНЕРГИИ!",
                "roulette_start": "🌀 ВИХРЬ РЕАЛЬНОСТИ...",
                "job_list": ["искал выход в желтых коридорах", "собирал миндальную воду", "чистил гудящие лампы", "рисовал карту уровня 0"],
                "stocks": {
                    "MWTR": {"name": "MandelWater Inc (MWTR)", "ticker": "MWTR", "desc": "Главный поставщик миндальной воды в Закулисье."},
                    "LMP": {"name": "LightGlow (LMP)", "ticker": "LMP", "desc": "Производитель бесконечно гудящих ламп."}
                }
            },
            "seasonal_disease": {"id": "reality_flu", "name": "Грипп Реальности", "desc": "Ваше тело мерцает. 20% шанс, что сообщение в чате превратится в глитч."},
            "events": [
                {"chance": 0.15, "msg": "\n\n🍶 <b>ВЫ НАШЛИ МИНДАЛЬНУЮ ВОДУ!</b> +{value} сыр.", "range": [5000, 15000]},
                {"chance": 0.05, "msg": "\n\n👾 <b>СУЩНОСТЬ ЗАМЕТИЛА ВАС!</b> -{value} сыр.", "range": [3000, 7000], "is_penalty": true},
                {"chance": 0.08, "msg": "\n\n🎒 <b>ВЫ НАШЛИ ЗАБЫТЫЙ РЮКЗАК!</b> Внутри было +{value} сыр.", "range": [2000, 8000]},
                {"chance": 0.04, "msg": "\n\n🔘 <b>СТРАННАЯ КНОПКА:</b> Вы нажали на нее и получили +{value} сыр. из ниоткуда.", "range": [10000, 25000]},
                {"chance": 0.03, "msg": "\n\n🔦 <b>СТАРЫЙ ФОНАРИК:</b> Вы продали его другому выжившему за +{value} сыр.", "range": [1000, 5000]},
                {"chance": 0.02, "msg": "\n\n🧩 <b>ГЛЮЧНЫЙ ЧИП:</b> Он странно вибрирует... Вы получили +{value} сыр.", "range": [30000, 50000]}
            ]
        }),
        "summer" => json!({
            "id": "summer",
            "name": "СЕЗОН 2: ЛЕТНИЙ КУРАЖ (SUMMER 2026)",
            "emoji": "☀️🏖️🍹",
            "description": "Наступило лето! Время отпусков, солнца и больших выигрышей.\n\n☀️ <b>ЛЕТНИЙ КУРАЖ:</b> Базовый заработок на работе увеличен на 20%, а промокоды приносят на 20% больше средств!\n\n📊 <b>ВЛИЯНИЕ НА МИР:</b>\n📈 Базовый заработок: +20%\n🍀 Летнее везение в играх: +15% к шансу выигрыша\n🔥 Доступны новые команды: /beach_spin, /summer_case, /resort_invest",
            "multiplier": 1.2,
            "glitch_chance": 0.0,
            "strings": {
                "tax": "🍹 Курортный сбор (Налог)",
                "balance": "☀️ Солнечные коины (Баланс)",
                "shop": "🏖️ Летний Базар",
                "shop_biz": "🏖️ Пляжные кафе",
                "shop_cars": "🛥️ Водные яхты",
                "work": "🍍 Сбор ананасов на пляже",
                "crime": "🥥 Кража кокосов у туристов",
                "bonus": "🍦 Летнее мороженое",
                "profile": "ЛИЧНОЕ ДЕЛО ОТДЫХАЮЩЕГО",
                "bank_label": "🏖️ Шезлонг-сейф",
                "bank_title": "🏦 ЛЕТНИЕ БАНКИ",
                "top_winner": "САМЫЙ АКТИВНЫЙ ТУРИСТ",
                "bj_start": "🏖️ КАЗИНО 'ПЛЯЖНЫЙ БРИЗ'",
                "bj_win": "🎉 ЛЕТНИЙ ДЖЕКПОТ!",
                "roulette_start": "🌀 КОЛЕСО ПЛЯЖНОГО ФОРТУНЫ...",
                "job_list": ["продавал кукурузу на пляже", "работал спасателем на вышке", "смешивал мохито в баре", "катал туристов на банане"],
                "stocks": {
                    "COCO": {"name": "CocoNut Co (COCO)", "ticker": "COCO", "desc": "Главный экспортер кокосового молока."},
                    "SUNS": {"name": "SunScreen Ltd (SUNS)", "ticker": "SUNS", "desc": "Крупнейший бренд солнцезащитных кремов."}
                }
            },
            "events": [
                {"chance": 0.15, "msg": "\n\n🍹 <b>ВЫ НАШЛИ КОКТЕЙЛЬ!</b> Освежает и дает +{value} сыр.", "range": [5000, 15000]},
                {"chance": 0.05, "msg": "\n\n🦀 <b>ВАС УКУСИЛ КРАБ!</b> Пришлось купить пластырь за -{value} сыр.", "range": [3000, 7000], "is_penalty": true},
                {"chance": 0.08, "msg": "\n\n🕶️ <b>ВЫ НАШЛИ ЗАБЫТЫЕ ОЧКИ!</b> Продали их за +{value} сыр.", "range": [2000, 8000]}
            ]
        }),
        "tayniy_baniy" => json!({
            "id": "tayniy_baniy",
            "name": "СЕЗОН 3: ДИКТОРЫ ТАЙНИЙ БАНИЙ (BATH 2026)",
            "emoji": "🛁🧖‍♂️🧼",
            "description": "Добро пожаловать в сезон Дикторов Тайний Баний!\n\n🛁 <b>ТАЙНЫ БАНИ:</b> Базовый заработок на работе увеличен на 10%!\n\n📊 <b>ВЛИЯНИЕ НА МИР:</b>\n📈 Базовый заработок: +10%\n🍀 Шанс получить редких дикторов!\n🔥 Доступны новые команды: /banya_case, /banya_spin, /banya_dictor",
            "multiplier": 1.1,
            "glitch_chance": 0.0,
            "strings": {
                "tax": "🧖‍♂️ Банный сбор (Налог)",
                "balance": "🧼 Банные коины (Баланс)",
                "shop": "🛁 Банная лавка",
                "shop_biz": "🧖‍♂️ Банные комплексы",
                "shop_cars": "🛢 Бочки для купания",
                "work": "🧼 Парение веником",
                "crime": "🧖‍♂️ Подслушивание в бане",
                "bonus": "🧼 Банное мыло",
                "profile": "ЛИЧНОЕ ДЕЛО БАНЩИКА",
                "bank_label": "🛁 Шкафчик в бане",
                "bank_title": "🏦 БАННЫЕ БАНКИ",
                "top_winner": "САМЫЙ ЧИСТЫЙ БАНЩИК",
                "bj_start": "🎰 КАЗИНО 'ТАЙНАЯ БАНЯ'",
                "bj_win": "🎉 БАННЫЙ ДЖЕКПОТ!",
                "roulette_start": "🌀 КРУЖЕНИЕ ВЕЙПА...",
                "job_list": ["вязал березовые веники", "поддавал пару в печь", "массажировал плечи", "разносил квас гостям"],
                "stocks": {
                    "VEIK": {"name": "Vennik & Co (VEIK)", "ticker": "VEIK", "desc": "Главный производитель березовых веников."},
                    "PAR": {"name": "SteamTech (PAR)", "ticker": "PAR", "desc": "Системы парогенерации нового поколения."}
                }
            },
            "seasonal_disease": {"id": "steam_fever", "name": "Банный Жар", "desc": "Вам слишком жарко. Температура зашкаливает!"},
            "events": [
                {"chance": 0.15, "msg": "\n\n🧖‍♂️ <b>ВЫ ОПАРИЛИСЬ ВЕНИКОМ!</b> Тело поет! Получено +{value} сыр.", "range": [5000, 15000]},
                {"chance": 0.05, "msg": "\n\n🔥 <b>ВЫ ОБОЖГЛИСЬ ПАРОМ!</b> Пришлось купить лед за -{value} сыр.", "range": [3000, 7000], "is_penalty": true},
                {"chance": 0.08, "msg": "\n\n🧼 <b>ВЫ НАШЛИ ЭЛИТНОЕ МЫЛО!</b> Продали его за +{value} сыр.", "range": [2000, 8000]}
            ]
        }),
        "warhammer" => json!({
            "id": "warhammer",
            "name": "СЕЗОН 4: ВАРХАММЕР 40,000 (WARHAMMER)",
            "emoji": "⚔️🛡️🦅",
            "description": "Во тьме далекого будущего есть только война!\n\n🦅 <b>БЛАГОСЛОВЕНИЕ ИМПЕРАТОРА:</b> Удача на вашей стороне! Шанс выигрыша во всех играх казино увеличен на 15%!\n\n📊 <b>ВЛИЯНИЕ НА МИР:</b>\n📈 Базовый заработок: Стабильный (100%)\n🍀 Благословение Бога-Императора: +15% к шансу выигрыша в играх!\n💥 Произошел глобальный вайп экономики: наступила новая эпоха Крестового Похода!",
            "multiplier": 1.0,
            "game_win_chance_boost": 15,
            "glitch_chance": 0.0,
            "strings": {
                "tax": "🦅 Имперская десятина (Налог)",
                "balance": "🪙 Имперские кредиты (Баланс)",
                "shop": "🏛️ Арсенал Адептус Механикус",
                "shop_biz": "🏭 Заводы Кузницы-Мира",
                "shop_cars": "🚀 Боевой транспорт Астартес",
                "work": "⚔️ Служба Империуму Человечества",
                "crime": "💀 Еретическая контрабанда",
                "bonus": "📜 Литания верности",
                "profile": "УЧЕТНАЯ КАРТОЧКА СЛУЖИТЕЛЯ ИМПЕРИУМА",
                "bank_label": "🛡️ Сейф Инквизиции",
                "bank_title": "🏛️ БАНК СВЯЩЕННОЙ ТЕРРЫ",
                "top_winner": "ВЕЛИКИЙ ИНКВИЗИТОР",
                "bj_start": "🎰 КАЗИНО 'СВЯЩЕННАЯ АКВИЛА'",
                "bj_win": "🎉 ТРИУМФ ИМПЕРИУМА!",
                "roulette_start": "🌀 КОЛЕСО ОМНИССИИ...",
                "job_list": [
                    "освящал священное снаряжение благовониями",
                    "нес вахту на оборонительной стене Кадии",
                    "составлял отчеты для Администратума",
                    "чистил болтер под молитву Богу-Машине"
                ],
                "stocks": {
                    "TECH": {"name": "Mechanicus Forges (TECH)", "ticker": "TECH", "desc": "Адептус Механикус: производство археотеха и вооружения."},
                    "NAV": {"name": "Navis Nobilite (NAV)", "ticker": "NAV", "desc": "Гильдия Навигаторов для безопасных варп-перелетов."}
                }
            },
            "seasonal_disease": {"id": "warp_taint", "name": "Варп-мутация", "desc": "Шепот Хаоса в вашей голове..."},
            "events": [
                {"chance": 0.15, "msg": "\n\n🦅 <b>БЛАГОСЛОВЕНИЕ ИМПЕРАТОРА:</b> Вы нашли святую реликвию! Получено +{value} сыр.", "range": [5000, 15000]},
                {"chance": 0.05, "msg": "\n\n💀 <b>ЗАСАДА КСЕНОСОВ:</b> Пришлось отстреливаться болтерами. Расходы на патроны: -{value} сыр.", "range": [3000, 7000], "is_penalty": true},
                {"chance": 0.08, "msg": "\n\n⚙️ <b>АРХЕОТЕХ МЕХАНИКУС:</b> Вы сдали древнюю деталь техножрецам за +{value} сыр.", "range": [2000, 8000]},
                {"chance": 0.04, "msg": "\n\n📜 <b>ИНДУЛЬГЕНЦИЯ ЭККЛЕЗИАРХИИ:</b> Премия за ревностную службу +{value} сыр.", "range": [10000, 25000]}
            ]
        }),
        "cozy_autumn" => json!({
            "id": "cozy_autumn",
            "name": "СЕЗОН 5: УЮТНАЯ ОСЕНЬ (COZY AUTUMN)",
            "emoji": "🍂☕🌧️",
            "description": "За окном моросит осенний дождь, шумит листва и пахнет сыростью.\nСамое время завернуться в тёплый плед, налить кружку горячего чая и крутить слоты!\n\n☕ <b>ТЕПЛО И УЮТ:</b> Базовый заработок на работе увеличен на 15%, а ежедневный бонус приносит на 25% больше сыроежек!\n\n📊 <b>ВЛИЯНИЕ НА МИР:</b>\n📈 Базовый заработок: +15%\n🍀 Осенний фарт в играх: +10% к шансу выигрыша!\n🍂 Доступны новые команды: /autumn_spin, /cozy_case, /tea",
            "multiplier": 1.15,
            "game_win_chance_boost": 10,
            "glitch_chance": 0.0,
            "strings": {
                "tax": "🍂 Листопадный сбор (Налог)",
                "balance": "🍁 Осенние сыроежки (Баланс)",
                "shop": "☕ Уютная Лавка",
                "shop_biz": "🧣 Осенние кофейни",
                "shop_cars": "🚗 Тёплый автотранспорт",
                "work": "🍂 Прогулка под осенним дождём",
                "crime": "🥷 Сбор чужих тыкв в огороде",
                "bonus": "☕ Горячий чай с корицей",
                "profile": "ЛИЧНОЕ ДЕЛО ОТДЫХАЮЩЕГО ПОД ПЛЕДОМ",
                "bank_label": "☕ Банка с заначкой",
                "bank_title": "🏦 УЮТНЫЙ ОСЕННИЙ БАНК",
                "top_winner": "ГЛАВНЫЙ ЛЮБИТЕЛЬ УЮТА",
                "bj_start": "🎰 КАЗИНО 'ОСЕННИЙ ВЕЧЕР'",
                "bj_win": "🎉 СОГРЕВАЮЩИЙ ДЖЕКПОТ!",
                "roulette_start": "🌀 ВИХРЬ КЛЕНОВЫХ ЛИСТЬЕВ...",
                "job_list": [
                    "собирал букет из кленовых листьев",
                    "заваривал пряный тыквенный латте",
                    "гулял в желтом дождевике по лужам",
                    "грелся у камина под теплым пледом",
                    "искал крепкие сыроежки под мокрыми березами",
                    "слушал стук дождя по подоконнику"
                ],
                "stocks": {
                    "TEA": {"name": "CozyTea Inc (TEA)", "ticker": "TEA", "desc": "Крупнейший поставщик согревающего чая и кофе."},
                    "PLD": {"name": "WarmPled Corp (PLD)", "ticker": "PLD", "desc": "Фабрика мягких шерстяных пледов и свитеров с оленями."}
                }
            },
            "seasonal_disease": {"id": "autumn_blues", "name": "Осенняя Хандра", "desc": "Хочется спать и пить какао. Вы иногда тихо вздыхаете в чат..."},
            "events": [
                {"chance": 0.15, "msg": "\n\n☕ <b>ВЫ НАШЛИ ТЕРМОС С ГОРЯЧИМ ЧАЕМ!</b> Стало теплее! Получено +{value} сыр.", "range": [5000, 15000]},
                {"chance": 0.05, "msg": "\n\n🌧️ <b>ВЫ ПРОМОКЛИ ПОД ЛИВНЕМ!</b> Пришлось купить сухие носки за -{value} сыр.", "range": [3000, 7000], "is_penalty": true},
                {"chance": 0.08, "msg": "\n\n🍁 <b>ЗОЛОТОЙ КЛЕНОВЫЙ ЛИСТ:</b> Вы нашли красивый листок и продали коллекционеру за +{value} сыр.", "range": [2000, 8000]},
                {"chance": 0.04, "msg": "\n\n🥧 <b>ТЫКВЕННЫЙ ПИРОГ:</b> Сосед угостил вас домашним пирогом! Получено +{value} сыр.", "range": [10000, 25000]}
            ]
        }),
        "analog_horror" => json!({
            "id": "analog_horror",
            "name": "СЕЗОН 6: АНАЛОГОВЫЙ ХОРРОР (ANALOG HORROR)",
            "emoji": "📼📺👁️",
            "description": "Эфир захвачен таинственным сигналом. По экрану ЭЛТ-телевизоров бегут помехи.\nНе доверяйте отражениям, не смотрите в выключенные кинескопы.\n\n📼 <b>АНАЛОГОВЫЙ СИГНАЛ:</b> Базовый заработок на работе увеличен на 20%!\n🛠 <b>БУСТ К ОБОРУДОВАНИЮ:</b> Аналоговые предметы (Плёнки VHS, Видеомагнитофоны, ЭЛТ-телевизоры, Радиоприёмники, Камеры Hi8, Запретные записи) дают <b>огромный бонус к зарплате на работе /work и преступлениях /crime</b>!\n🔍 Во время работы можно найти редкое аналоговое оборудование прямо в инвентарь!\n\n📊 <b>ВЛИЯНИЕ НА МИР:</b>\n📈 Базовый заработок: +20%\n⚡️ Буст от оборудования VHS: до +175% к заработку!\n🍀 Фарт в играх: +5% к шансу выигрыша!\n📼 Доступны новые команды: /vhs_spin, /vhs_case, /tape",
            "multiplier": 1.20,
            "game_win_chance_boost": 5,
            "glitch_chance": 0.08,
            "strings": {
                "tax": "📼 Эфирный сбор (Налог)",
                "balance": "💰 Сыроежки (Баланс)",
                "shop": "📺 Магазин Аналоговой Электроники",
                "shop_biz": "📡 Телевизионные станции",
                "shop_cars": "🚐 Фургоны телерадиовещания",
                "work": "📻 Перехват аналогового сигнала",
                "crime": "📼 Взлом телеэфира",
                "bonus": "📼 Чистая кассета с бонусом",
                "profile": "ЛИЧНОЕ ДЕЛО ОПЕРАТОРА VHS",
                "bank_label": "📺 ЭЛТ-сейф",
                "bank_title": "📼 АНАЛОГОВЫЙ БАНК",
                "top_winner": "ЛУЧШИЙ ТЕЛЕОПЕРАТОР",
                "bj_start": "🎰 КАЗИНО 'СТАТИЧЕСКИЙ ШУМ'",
                "bj_win": "🎉 ЧИСТЫЙ СИГНАЛ!",
                "roulette_start": "🌀 НАСТРОЙКА КАНАЛОВ...",
                "job_list": [
                    "оцифровывал старые VHS-кассеты",
                    "настраивал антенну ЭЛТ-телевизора под шум помех",
                    "слушал ночной аварийный эфир по радио",
                    "исследовал заброшенную телевышку",
                    "расшифровывал зашифрованное послание в помехах",
                    "чистил считывающие головки видеомагнитофона"
                ],
                "stocks": {
                    "VHS": {"name": "VHS Static Corp (VHS)", "ticker": "VHS", "desc": "Производство магнитных плёнок и аналоговых видеокассет."},
                    "CRT": {"name": "CathodeRay Tech (CRT)", "ticker": "CRT", "desc": "Завод по выпуску кинескопов и ЭЛТ-мониторов."}
                }
            },
            "seasonal_disease": {"id": "vhs_syndrome", "name": "Аналоговый синдром", "desc": "Помехи перед глазами, искажение частот и шепот из динамиков..."},
            "events": [
                {"chance": 0.15, "msg": "\n\n📺 <b>ТЕСТ ЭКСТРЕННОГО ОПОВЕЩЕНИЯ:</b> Эфир прерван! Вам перечислено за перехват частоты +{value} сыр.", "range": [5000, 15000]},
                {"chance": 0.05, "msg": "\n\n👤 <b>ВСТРЕЧА С АЛЬТЕРНАТИВОМ:</b> Вы услышали свой голос из темноты... Потеряно -{value} сыр.", "range": [3000, 7000], "is_penalty": true},
                {"chance": 0.08, "msg": "\n\n📻 <b>РАСШИФРОВКА СИГНАЛА:</b> На частоте 462 МГц найдена скрытая запись! Награда: +{value} сыр.", "range": [2000, 8000]},
                {"chance": 0.04, "msg": "\n\n📼 <b>РЕДКАЯ БОБИНА ПЛЁНКИ:</b> Вы продали чистую японскую кассету коллекционеру за +{value} сыр.", "range": [10000, 25000]}
            ]
        }),
        "new_year_prep" => json!({
            "id": "new_year_prep",
            "name": "СЕЗОН 7: ПОДГОТОВКА К НОВОМУ ГОДУ",
            "emoji": "🎄🥂❄️",
            "description": "Прошло 3 месяца... Наступает предновогодняя суета!\nВсе чистят карманы с нуля, ставят ёлки, закупают мандарины и готовятся к бою курантов!\n\n🎄 <b>НОВОГОДНИЙ СТАРТ С ЧИСТОГО ЛИСТА:</b> Базовый заработок увеличен на 25%, а праздничная удача даёт +10% к шансу выигрыша в играх казино!\n\n📊 <b>ВЛИЯНИЕ НА МИР:</b>\n📈 Базовый заработок: +25%\n🍀 Праздничный фарт в играх: +10% к шансу выигрыша!\n🧹 Полный глобальный сброс: все балансы, банки, вклады, инвентари, карты и престижи обнулены!\n🎁 Доступны команды: /ny_spin, /ny_case, /mandarin",
            "multiplier": 1.25,
            "game_win_chance_boost": 10,
            "glitch_chance": 0.0,
            "strings": {
                "tax": "❄️ Новогодний сбор на ёлки (Налог)",
                "balance": "🍊 Сыроежки (Баланс)",
                "shop": "🎄 Новогодняя Ярмарка",
                "shop_biz": "🏭 Фабрики фейерверков",
                "shop_cars": "🛷 Новогодние сани и кортежи",
                "work": "🎁 Упаковка новогодних подарков",
                "crime": "🥷 Кража оливье и мандаринов",
                "bonus": "🥂 Предновогодний тост",
                "profile": "НОВОГОДНЕЕ ДЕЛО",
                "bank_label": "🎁 Под ёлкой (Банк)",
                "bank_title": "🎄 БАНКИ ПРЕДНОВОГОДНЕЙ СТОЛИЦЫ",
                "top_winner": "ГЛАВНЫЙ ДЕД МОРОЗ",
                "bj_start": "🎄 КАЗИНО 'ГОЛУБОЙ ОГОНЁК'",
                "bj_win": "🎉 НОВОГОДНИЙ ДЖЕКПОТ!",
                "roulette_start": "❄️ ВЬЮГА РУЛЕТКИ...",
                "job_list": [
                    "наряжал 50-метровую ёлку на главной площади",
                    "фасовал ящики с абхазскими мандаринами",
                    "вешал гирлянды по всему городу",
                    "резал ведро оливье к новогоднему столу",
                    "тестировал салюты на крыше небоскрёба",
                    "упаковывал подарки от Деда Мороза"
                ],
                "stocks": {
                    "OLIV": {"name": "Olivie & Co (OLIV)", "ticker": "OLIV", "desc": "Монополист по зелёному горошку и майонезу к 31 декабря."},
                    "MAND": {"name": "Abkhazia Mandarins (MAND)", "ticker": "MAND", "desc": "Главный поставщик праздничных мандаринов."}
                }
            },
            "seasonal_disease": {"id": "tangerine_allergy", "name": "Мандариновый передоз", "desc": "Вы съели слишком много новогодних мандаринов и слегка пожелтели."},
            "events": [
                {"chance": 0.15, "msg": "\n\n🍊 <b>ВЫ НАШЛИ ЯЩИК МАНДАРИНОВ!</b> Продали на ярмарке за +{value} сыр.", "range": [5000, 15000]},
                {"chance": 0.05, "msg": "\n\n🎆 <b>ПЕТАРДА РВАНУЛА В КАРМАНЕ!</b> Купили новую куртку за -{value} сыр.", "range": [3000, 7000], "is_penalty": true},
                {"chance": 0.08, "msg": "\n\n🎁 <b>ЗАБЫТЫЙ ПОДАРОК ПОД ЁЛКОЙ:</b> Внутри лежало +{value} сыр.", "range": [2000, 8000]},
                {"chance": 0.04, "msg": "\n\n🥂 <b>ПРЕМИЯ ОТ ДЕДА МОРОЗА:</b> За хорошее поведение вам начислили +{value} сыр.", "range": [10000, 25000]}
            ]
        }),
        _ => return None,
    };
    Some(tpl)
}

pub const SEASON_IDS: &[&str] = &[
    "backrooms",
    "summer",
    "tayniy_baniy",
    "warhammer",
    "cozy_autumn",
    "analog_horror",
    "new_year_prep",
];

pub async fn get_season_config(db: &Arc<dyn Database>, cache: &GlobalCache) -> Value {
    if let Some(cached) = cache.get("current_season") {
        return cached;
    }
    let data = match db.get_doc("bot_settings/season").await {
        Ok(Some(doc)) => doc,
        Ok(None) => {
            let def = json!({ "active": false });
            let _ = db.set_doc("bot_settings/season", def.clone(), false).await;
            def
        }
        Err(_) => json!({ "active": false }),
    };
    cache.set("current_season", data.clone(), Some(300.0));
    data
}

pub async fn get_season_string(
    db: &Arc<dyn Database>,
    cache: &GlobalCache,
    key: &str,
    default: &str,
) -> String {
    let cfg = get_season_config(db, cache).await;
    if !cfg.get("active").and_then(|v| v.as_bool()).unwrap_or(false) {
        return default.to_string();
    }
    cfg.get("strings")
        .and_then(|s| s.get(key))
        .and_then(|v| v.as_str())
        .unwrap_or(default)
        .to_string()
}

/// Applies HTML-safe glitch corruption when a season with `glitch_chance > 0` is active.
pub fn apply_glitch_with_cfg(text: &str, cfg: &Value) -> String {
    if text.is_empty() || !cfg.get("active").and_then(|v| v.as_bool()).unwrap_or(false) {
        return text.to_string();
    }
    let mut chance = cfg
        .get("glitch_chance")
        .and_then(|v| v.as_f64())
        .unwrap_or(0.0);
    if chance <= 0.0 {
        return text.to_string();
    }

    let mut rng = rand::thread_rng();
    if rng.gen::<f64>() < 0.05 {
        chance = 0.8;
    }
    if rng.gen::<f64>() > chance {
        return text.to_string();
    }

    const GLITCHES: &[char] = &[
        'ζ', '⧫', '☠', '☣', '⌬', '⌁', '⟁', '╳', '░', '█', '▓', '▒', '▯', '⫸',
    ];
    let re = html_tag_regex();
    let mut parts: Vec<String> = Vec::new();
    let mut last = 0;
    for m in re.find_iter(text) {
        if m.start() > last {
            parts.push(text[last..m.start()].to_string());
        }
        parts.push(m.as_str().to_string());
        last = m.end();
    }
    if last < text.len() {
        parts.push(text[last..].to_string());
    }

    let g_type = *["chars", "scramble_safe", "insert"]
        .choose(&mut rng)
        .unwrap();

    match g_type {
        "chars" => {
            for p in &mut parts {
                if p.starts_with('<') {
                    continue;
                }
                let mut chars: Vec<char> = p.chars().collect();
                if chars.is_empty() {
                    continue;
                }
                let upper = (chars.len() / 3).max(1).min(4);
                let replacements = rng.gen_range(1..=upper);
                for _ in 0..replacements {
                    let idx = rng.gen_range(0..chars.len());
                    if !matches!(chars[idx], ' ' | '\n' | '&' | ';' | '#') {
                        chars[idx] = *GLITCHES.choose(&mut rng).unwrap();
                    }
                }
                *p = chars.into_iter().collect();
            }
        }
        "scramble_safe" => {
            let indices: Vec<usize> = parts
                .iter()
                .enumerate()
                .filter(|(_, p)| !p.starts_with('<') && p.trim().chars().count() > 3)
                .map(|(i, _)| i)
                .collect();
            if let Some(&target_idx) = indices.choose(&mut rng) {
                let mut words: Vec<String> = parts[target_idx]
                    .split_whitespace()
                    .map(ToString::to_string)
                    .collect();
                if words.len() > 1 {
                    let w_idx = rng.gen_range(0..words.len());
                    if !words[w_idx].contains('&') && words[w_idx].chars().count() > 2 {
                        let mut w: Vec<char> = words[w_idx].chars().collect();
                        w.shuffle(&mut rng);
                        words[w_idx] = w.into_iter().collect();
                        parts[target_idx] = words.join(" ");
                    }
                }
            }
        }
        "insert" => {
            let indices: Vec<usize> = parts
                .iter()
                .enumerate()
                .filter(|(_, p)| !p.starts_with('<') && !p.trim().is_empty())
                .map(|(i, _)| i)
                .collect();
            if let Some(&target_idx) = indices.choose(&mut rng) {
                let chars: Vec<char> = parts[target_idx].chars().collect();
                let pos = rng.gen_range(0..=chars.len());
                let g_ch = *GLITCHES.choose(&mut rng).unwrap();
                let g_cnt = rng.gen_range(1..=3);
                let ins: String = std::iter::repeat_n(g_ch, g_cnt).collect();
                let left: String = chars[..pos].iter().collect();
                let right: String = chars[pos..].iter().collect();
                parts[target_idx] = format!("{left}{ins}{right}");
            }
        }
        _ => {}
    }

    let mut res = parts.concat();
    if rng.gen::<f64>() < 0.1 {
        let noises = [
            " *бзззт*",
            " (гудение ламп)",
            " ...вы слышите шаги...",
            " [ОШИБКА СИНХРОНИЗАЦИИ]",
        ];
        res.push_str(noises.choose(&mut rng).unwrap());
    }
    res
}

pub async fn get_glitch_text(db: &Arc<dyn Database>, cache: &GlobalCache, text: &str) -> String {
    if text.is_empty() {
        return String::new();
    }
    let cfg = get_season_config(db, cache).await;
    apply_glitch_with_cfg(text, &cfg)
}

const ANALOG_WORK_BOOSTS: &[(&str, f64, &str)] = &[
    ("vhs_tape", 0.15, "Плёнка VHS"),
    ("vhs_player", 0.20, "Видеомагнитофон Panasonic"),
    ("crt_tv", 0.25, "ЭЛТ-телевизор «Рубин»"),
    ("anomaly_radio", 0.30, "Радиоприёмник аномалий"),
    ("hi8_camera", 0.35, "Камера Hi8"),
    ("forbidden_tape", 0.50, "Запись «НЕ СМОТРИ»"),
];

pub async fn apply_season_logic(
    db: &Arc<dyn Database>,
    cache: &GlobalCache,
    user_mgr: &UserManager,
    chat_id: i64,
    user_id: i64,
    base_value: i64,
) -> (i64, String) {
    let cfg = get_season_config(db, cache).await;
    if !cfg.get("active").and_then(|v| v.as_bool()).unwrap_or(false) {
        return (base_value, String::new());
    }

    let mult = cfg
        .get("multiplier")
        .and_then(|v| v.as_f64())
        .unwrap_or(1.0);
    let mut final_value = (base_value as f64 * mult) as i64;
    let mut msg = String::new();

    // Generate all RNG outcomes in a synchronous block before awaits (Send-safe)
    let (dist_opt, event_outcome, echo_triggered, dictor_drop, analog_drop, analog_sick) = {
        let mut rng = rand::thread_rng();

        let dist_opt = if rng.gen::<f64>() < 0.15 {
            Some(rng.gen_range(0.1_f64..2.5_f64))
        } else {
            None
        };

        let mut ev_out: Option<(i64, bool, String)> = None;
        if let Some(events) = cfg.get("events").and_then(|v| v.as_array()) {
            let rnd = rng.gen::<f64>();
            let mut cum = 0.0;
            for ev in events {
                cum += ev.get("chance").and_then(|v| v.as_f64()).unwrap_or(0.0);
                if rnd < cum {
                    let lo = ev
                        .get("range")
                        .and_then(|r| r.get(0))
                        .and_then(|v| v.as_i64())
                        .unwrap_or(1000);
                    let hi = ev
                        .get("range")
                        .and_then(|r| r.get(1))
                        .and_then(|v| v.as_i64())
                        .unwrap_or(5000);
                    let mut val = rng.gen_range(lo..=hi.max(lo));
                    let template = ev.get("msg").and_then(|v| v.as_str()).unwrap_or("");
                    let is_pen = ev
                        .get("is_penalty")
                        .and_then(|v| v.as_bool())
                        .unwrap_or(false);
                    let formatted = if rng.gen::<f64>() < 0.05 {
                        val *= 3;
                        template
                            .replace("{value}", &val.to_string())
                            .replace('!', " (ИДЕАЛЬНОЕ СОСТОЯНИЕ)!!!")
                    } else {
                        template.replace("{value}", &val.to_string())
                    };
                    ev_out = Some((val, is_pen, formatted));
                    break;
                }
            }
        }

        let echo = rng.gen::<f64>() < 0.03;

        let sid = cfg.get("id").and_then(|v| v.as_str()).unwrap_or("");
        let dictor = if sid == "tayniy_baniy" && rng.gen::<f64>() < 0.08 {
            const DICTORS: &[(&str, &str, &str, &str, f64)] = &[
                ("dictor_common", "обычный диктор тайний баний", "Обычный", "⚪", 45.0),
                ("dictor_simple", "простой диктор тайний баний", "Простой", "⚪", 25.0),
                ("dictor_basic", "базовый диктор тайний баний", "Базовый", "⚪", 15.0),
                ("dictor_uncommon", "необычный диктор тайний баний", "Необычный", "🟢", 6.0),
                ("dictor_rare", "редкий диктор тайний баний", "Редкий", "🔵", 4.0),
                ("dictor_epic", "эпический диктор тайний баний", "Эпический", "🟣", 2.0),
                ("dictor_legendary", "легендарный диктор тайний баний", "Легендарный", "🟡", 1.5),
                ("dictor_mythic", "мифический диктор тайний баний", "Мифический", "🔴", 0.8),
                ("dictor_cosmic", "космический диктор тайний баний", "Космический", "🌌", 0.4),
                ("dictor_divine", "божественный диктор тайний баний", "Божественный", "⚡", 0.1),
            ];
            let total_w: f64 = DICTORS.iter().map(|d| d.4).sum();
            let mut pick = rng.gen::<f64>() * total_w;
            let mut chosen = DICTORS[0];
            for d in DICTORS {
                pick -= d.4;
                if pick <= 0.0 {
                    chosen = *d;
                    break;
                }
            }
            Some(chosen)
        } else {
            None
        };

        let (a_drop, a_sick) = if sid == "analog_horror" {
            let drop = if rng.gen::<f64>() < 0.10 {
                const DROPS: &[(&str, &str, f64)] = &[
                    ("vhs_tape", "📼 Плёнка с помехами (VHS)", 60.0),
                    ("vhs_player", "📼 Видеомагнитофон Panasonic", 24.0),
                    ("crt_tv", "📺 ЭЛТ-телевизор «Рубин-714»", 10.0),
                    ("anomaly_radio", "📻 Радиоприёмник аномалий", 4.0),
                    ("hi8_camera", "📹 Плёночная камера Hi8", 1.5),
                    ("forbidden_tape", "📼 Запретная запись «НЕ СМОТРИ»", 0.5),
                ];
                let tw: f64 = DROPS.iter().map(|d| d.2).sum();
                let mut pick = rng.gen::<f64>() * tw;
                let mut chosen = DROPS[0];
                for d in DROPS {
                    pick -= d.2;
                    if pick <= 0.0 {
                        chosen = *d;
                        break;
                    }
                }
                Some((chosen.0, chosen.1))
            } else {
                None
            };
            (drop, rng.gen::<f64>() < 0.04)
        } else {
            (None, false)
        };

        (dist_opt, ev_out, echo, dictor, a_drop, a_sick)
    };

    if let Some(distortion) = dist_opt {
        final_value = (final_value as f64 * distortion) as i64;
        if distortion < 0.5 {
            msg = "\n\n🌀 <b>ИСКАЖЕНИЕ:</b> Реальность сжалась, ваша добыча почти исчезла..."
                .to_string();
        } else if distortion > 2.0 {
            msg = "\n\n✨ <b>АНОМАЛИЯ:</b> Вещи из параллельного слоя выпали в ваш карман! Добыча увеличена!"
                .to_string();
        }
    }

    if let Some((val, is_pen, formatted)) = event_outcome {
        msg = formatted;
        let delta = if is_pen { -val } else { val };
        let _ = user_mgr.update_user_balance(chat_id, user_id, delta, None).await;
    }

    if echo_triggered {
        msg.push_str(
            "\n\n👥 <b>ЭХО:</b> Вы слышите шаги сзади... Это вы сами из прошлого! Награда дублирована.",
        );
        let _ = user_mgr
            .update_user_balance(chat_id, user_id, final_value, None)
            .await;
    }

    if let Some((id, name, rarity, color, _)) = dictor_drop {
        let is_biz = find_item(id)
            .map(|i| matches!(i.action, crate::shop_catalog::ItemAction::Business))
            .unwrap_or(false);
        if let Ok(true) = user_mgr
            .add_item_to_inventory(chat_id, user_id, id, 1, is_biz)
            .await
        {
            msg.push_str(&format!(
                "\n\n🖤🐇 <b>НАХОДКА!</b> Вы нашли: <code>{name}</code> (черный кролик 🖤🐇, {color} {rarity})! Он добавлен в ваш /inventory."
            ));
        }
    }

    if cfg.get("id").and_then(|v| v.as_str()) == Some("analog_horror") {
        if let Ok(u_data) = user_mgr.get_user_data(chat_id, user_id, None, None).await {
            if let Some(inv) = u_data.get("inventory").and_then(|v| v.as_object()) {
                let mut total_boost = 0.0;
                let mut names = Vec::new();
                for &(it_id, boost, it_name) in ANALOG_WORK_BOOSTS {
                    if inv.get(it_id).and_then(|v| v.as_i64()).unwrap_or(0) > 0 {
                        total_boost += boost;
                        names.push(format!("{it_name} (+{}%)", (boost * 100.0) as i64));
                    }
                }
                if total_boost > 0.0 {
                    let extra_cash = (base_value as f64 * total_boost) as i64;
                    final_value += extra_cash;
                    let pct = (total_boost * 100.0).round() as i64;
                    msg.push_str(&format!(
                        "\n📼 <b>АНАЛОГОВЫЙ БУСТ ОБОРУДОВАНИЯ (+{pct}%):</b> +<b>{extra_cash}</b> сыр. от ваших предметов ({})!",
                        names.join(", ")
                    ));
                }
            }
            if let Some((drop_id, drop_name)) = analog_drop {
                if let Ok(true) = user_mgr
                    .add_item_to_inventory(chat_id, user_id, drop_id, 1, false)
                    .await
                {
                    msg.push_str(&format!(
                        "\n\n📼 <b>АНАЛОГОВАЯ НАХОДКА!</b> Среди статического шума вы нашли: <code>{drop_name}</code>! Он добавлен в ваш /inventory и усиливает доход."
                    ));
                }
            }
            if analog_sick {
                let active_d =
                    get_active_diseases(db, cache, user_mgr, chat_id, user_id, Some(&u_data)).await;
                if !active_d.iter().any(|s| s == "vhs_syndrome") {
                    let mut curr = u_data
                        .get("diseases")
                        .and_then(|v| v.as_object())
                        .cloned()
                        .unwrap_or_default();
                    curr.insert("vhs_syndrome".to_string(), json!(now_secs() + 1800.0));
                    let _ = user_mgr
                        .update_user_field(chat_id, user_id, "diseases", Value::Object(curr))
                        .await;
                    msg.push_str(
                        "\n\n⚠️ <b>АНАЛОГОВЫЙ СИНДРОМ:</b> В ушах зазвенело, а перед глазами поплыли помехи... Вы заразились Аналоговым синдромом! Используйте <code>/tape</code> или аптечку, чтобы снять эффект.",
                    );
                }
            }
        }
    }

    (final_value, apply_glitch_with_cfg(&msg, &cfg))
}

/// Shared economy wipe helper for seasonal resets and `/hard_wipe`.
pub async fn execute_full_economy_wipe(
    state: &Arc<AppState>,
    preserve_dictors: bool,
    wipe_banks: bool,
    full_reset: bool,
) -> (i64, i64, i64) {
    let now_ts = now_secs() as i64;
    let mut users_wiped = 0_i64;
    let mut banks_wiped = 0_i64;
    let mut clans_wiped = 0_i64;

    state.user_mgr.clear_user_cache_safely().await;
    if wipe_banks {
        state.bank_cache.clear();
    }
    if full_reset {
        state.battle_pass.reset_all().await;
    }

    // Reset crypto & stocks
    let (p1, p2) = {
        let mut rng = rand::thread_rng();
        (rng.gen_range(100..=500), rng.gen_range(100..=500))
    };
    let _ = state
        .db
        .set_doc(
            "bot_settings/crypto_coins",
            json!({
                "coins": {
                    "chsyr": {"name": "Китайская Сыроежка", "ticker": "CH_SYR", "prices": [p1], "creator": 0},
                    "espsyr": {"name": "Испанская Сыроежка", "ticker": "ESP_SYR", "prices": [p2], "creator": 0}
                },
                "last_update": now_ts
            }),
            false,
        )
        .await;

    let mut stock_prices = serde_json::Map::new();
    {
        let mut rng = rand::thread_rng();
        for cid in crate::handlers::stocks::base_companies().keys() {
            stock_prices.insert(cid.clone(), json!([rng.gen_range(1000..=5000)]));
        }
    }
    let _ = state
        .db
        .set_doc(
            "bot_settings/stocks",
            json!({
                "last_update": now_ts,
                "prices": stock_prices,
                "news": "Рынок открылся после сезонного сброса."
            }),
            false,
        )
        .await;

    let mut target_cids: std::collections::BTreeSet<String> = state
        .get_whitelist(false)
        .await
        .keys()
        .map(|c| c.to_string())
        .collect();
    if let Ok(chats_docs) = state.db.list_collection("chats").await {
        for (cid, _) in chats_docs {
            target_cids.insert(cid);
        }
    }

    for cid in target_cids {
        if wipe_banks {
            for (bid, _) in state
                .db
                .list_collection(&format!("chats/{cid}/banks"))
                .await
                .unwrap_or_default()
            {
                if state
                    .db
                    .delete_doc(&format!("chats/{cid}/banks/{bid}"))
                    .await
                    .is_ok()
                {
                    banks_wiped += 1;
                }
            }
            for (clid, _) in state
                .db
                .list_collection(&format!("chats/{cid}/clans"))
                .await
                .unwrap_or_default()
            {
                let mut m = serde_json::Map::new();
                m.insert("treasury".into(), json!(0));
                if state
                    .db
                    .update_doc(&format!("chats/{cid}/clans/{clid}"), m)
                    .await
                    .is_ok()
                {
                    clans_wiped += 1;
                }
            }
        }
        for (uid, u_data) in state
            .db
            .list_collection(&format!("chats/{cid}/users"))
            .await
            .unwrap_or_default()
        {
            let preserved: serde_json::Map<String, Value> = if preserve_dictors {
                u_data
                    .get("inventory")
                    .and_then(|v| v.as_object())
                    .map(|inv| {
                        inv.iter()
                            .filter(|(k, _)| k.starts_with("dictor_"))
                            .map(|(k, v)| (k.clone(), v.clone()))
                            .collect()
                    })
                    .unwrap_or_default()
            } else {
                serde_json::Map::new()
            };

            let mut fields = serde_json::Map::new();
            fields.insert("balance".into(), json!(500));
            fields.insert("inventory".into(), Value::Object(preserved));
            fields.insert("debts".into(), json!({}));
            fields.insert("unsettled_transfers".into(), json!([]));
            if wipe_banks {
                for (k, v) in [
                    ("bank_deposit", json!(0)),
                    ("bank_name", Value::Null),
                    ("deposit_start_time", json!(0)),
                    ("is_banker", json!(false)),
                    ("co_banker_of", Value::Null),
                    ("biz_levels", json!({})),
                    ("stocks_portfolio", json!({})),
                    ("crypto_portfolio", json!({})),
                    ("skills", json!({})),
                    ("pet", Value::Null),
                    ("escort_count", json!(0)),
                    ("meme_cards", json!({})),
                    ("card_shards", json!(0)),
                    ("card_pity", json!(0)),
                    ("card_levels", json!({})),
                    ("claimed_card_sets", json!([])),
                    ("favorite_card_id", Value::Null),
                    ("opened_cases_count", json!(0)),
                    ("last_free_card_case_ts", json!(0)),
                    ("prestige_level", json!(0)),
                    ("prestige_coins", json!(0)),
                    ("prestige_inventory", json!({})),
                    ("prestige_biz_levels", json!({})),
                ] {
                    fields.insert(k.into(), v);
                }
                if full_reset {
                    for (k, v) in [
                        ("prestige_last_time", json!(0)),
                        ("last_prestige_time", json!(0.0)),
                        ("v2", json!({})),
                        ("diseases", json!({})),
                        ("last_bonus_time", json!(0)),
                        ("last_daily_time", json!(0)),
                        ("last_work_time", json!(0)),
                        ("last_crime_time", json!(0)),
                    ] {
                        fields.insert(k.into(), v);
                    }
                }
            }
            if state
                .db
                .set_doc(&format!("chats/{cid}/users/{uid}"), Value::Object(fields), true)
                .await
                .is_ok()
            {
                users_wiped += 1;
            }
        }
    }

    state.user_mgr.discard_user_cache().await;
    if wipe_banks {
        state.bank_cache.clear();
    }

    (users_wiped, banks_wiped, clans_wiped)
}

pub async fn perform_season_transition(
    state: &Arc<AppState>,
    new_season_id: &str,
    do_wipe: bool,
    wipe_banks: Option<bool>,
    duration_days: i64,
    preserve_dictors: Option<bool>,
    full_reset: Option<bool>,
) -> Value {
    let wipe_banks = wipe_banks.unwrap_or(!matches!(new_season_id, "cozy_autumn" | "analog_horror"));
    let preserve_dictors = preserve_dictors.unwrap_or(true);
    let full_reset = full_reset.unwrap_or(new_season_id == "new_year_prep");

    let _guard = state.season_transition_lock.lock().await;
    let Some(mut new_cfg) = season_template(new_season_id) else {
        return json!({ "status": "error", "message": "Неизвестный шаблон сезона" });
    };

    if let Ok(Some(cur)) = state.db.get_doc("bot_settings/season").await {
        if cur.get("last_wiped_season").and_then(|v| v.as_str()) == Some(new_season_id)
            && cur.get("id").and_then(|v| v.as_str()) == Some(new_season_id)
        {
            return json!({ "status": "already_executed", "season": new_season_id });
        }
    }

    let now_ts = now_secs() as i64;
    new_cfg["active"] = json!(true);
    new_cfg["end_time"] = json!(now_ts + 86400 * duration_days);
    new_cfg["last_wiped_season"] = json!(new_season_id);
    new_cfg["wiped_at"] = json!(now_ts);

    let _ = state.db.set_doc("bot_settings/season", new_cfg.clone(), false).await;
    state.cache.delete("current_season");

    let (users_wiped, banks_wiped, clans_wiped) = if do_wipe {
        execute_full_economy_wipe(state, preserve_dictors, wipe_banks, full_reset).await
    } else {
        (0, 0, 0)
    };

    let s_name = new_cfg.get("name").and_then(|v| v.as_str()).unwrap_or(new_season_id);
    let s_desc = new_cfg.get("description").and_then(|v| v.as_str()).unwrap_or("");
    let announce = format!(
        "🏆 <b>НОВЫЙ СЕЗОН ОБЪЯВЛЕН: {s_name}!</b> 🏆\n\
         ━━━━━━━━━━━━━━━━━━━━━━━━━━\n\
         {s_desc}\n\n\
         👉 Подробнее: <code>/season</code>\n\
         ━━━━━━━━━━━━━━━━━━━━━━━━━━"
    );

    let st_bg = Arc::clone(state);
    let sid_owned = new_season_id.to_string();
    tokio::spawn(async move {
        let wl = st_bg.get_whitelist(false).await;
        let mut sent = 0usize;
        for cid in wl.keys() {
            if st_bg.bot.send_html(*cid, announce.clone()).await.is_ok() {
                sent += 1;
            }
            tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        }
        if st_bg.config.creator_id != 0 {
            let _ = st_bg
                .bot
                .send_html(
                    st_bg.config.creator_id,
                    format!(
                        "📢 <b>АВТОМАТИЧЕСКАЯ РОТАЦИЯ СЕЗОНА ЗАВЕРШЕНА!</b>\n\
                         🏆 Новый сезон: <b>{sid_owned}</b>\n\
                         🧹 Обнулено игроков: <b>{users_wiped}</b>, банков: <b>{banks_wiped}</b>, кланов: <b>{clans_wiped}</b>\n\
                         📢 Оповещено чатов: <b>{sent}</b>"
                    ),
                )
                .await;
        }
    });

    json!({
        "status": "success",
        "season": new_season_id,
        "users_wiped": users_wiped,
        "banks_wiped": banks_wiped,
        "clans_wiped": clans_wiped,
    })
}

pub async fn season_rotator_task(state: Arc<AppState>) {
    tracing::info!("🛡️ Фоновый воркер ротации сезонов запущен.");
    loop {
        tokio::time::sleep(std::time::Duration::from_secs(30)).await;
        let cfg = get_season_config(&state.db, &state.cache).await;
        if !cfg.get("active").and_then(|v| v.as_bool()).unwrap_or(false) {
            continue;
        }
        let end_time = cfg.get("end_time").and_then(|v| v.as_i64()).unwrap_or(0);
        let now = now_secs() as i64;
        if end_time > 0 && now >= end_time {
            let cur_id = cfg.get("id").and_then(|v| v.as_str()).unwrap_or("");
            match cur_id {
                "tayniy_baniy" => {
                    perform_season_transition(&state, "warhammer", true, None, 30, None, None).await;
                }
                "warhammer" => {
                    perform_season_transition(&state, "cozy_autumn", true, Some(false), 30, None, None).await;
                }
                "new_year_prep" => {
                    if cfg.get("last_wiped_season").and_then(|v| v.as_str()) != Some("new_year_prep") {
                        perform_season_transition(&state, "new_year_prep", true, Some(true), 30, Some(true), Some(true)).await;
                    }
                }
                _ => {
                    perform_season_transition(&state, "new_year_prep", true, Some(true), 30, Some(true), Some(true)).await;
                }
            }
        }
    }
}

pub async fn cmd_season(state: &AppState, bot: &BotClient, message: &Message) {
    let cfg = get_season_config(&state.db, &state.cache).await;
    if !cfg.get("active").and_then(|v| v.as_bool()).unwrap_or(false) {
        let _ = bot
            .send_html(
                message.chat.id,
                "⏸ Сейчас нет активного сезона. Ждите анонсов!",
            )
            .await;
        return;
    }

    let remain = cfg.get("end_time").and_then(|v| v.as_i64()).unwrap_or(0) - now_secs() as i64;
    if remain < 0 {
        let _ = bot
            .send_html(
                message.chat.id,
                "🏁 Сезон подошел к концу! Подводим итоги...",
            )
            .await;
        return;
    }

    let days = remain / 86400;
    let hours = (remain % 86400) / 3600;
    let name = cfg.get("name").and_then(|v| v.as_str()).unwrap_or("Сезон");
    let desc = cfg
        .get("description")
        .and_then(|v| v.as_str())
        .unwrap_or("");

    let text = format!(
        "🏆 <b>{name}</b> 🏆\n\
         ━━━━━━━━━━━━━━━━━━━━\n\
         {desc}\n\n\
         ⏳ Осталось: <b>{days}д. {hours}ч.</b>\n\
         ━━━━━━━━━━━━━━━━━━━━\n\
         <i>Используйте /work и /crime, чтобы искать выход!</i>"
    );
    let _ = bot.send_html(message.chat.id, text).await;
}

pub async fn cmd_set_season(
    state: &AppState,
    bot: &BotClient,
    message: &Message,
    raw_cmd: &str,
    raw_args: &str,
) {
    let Some(user) = &message.from else { return };
    if user.id != state.config.creator_id {
        return;
    }

    let season_id = if raw_cmd == "start_season_1" {
        "backrooms".to_string()
    } else {
        let first = raw_args
            .split_whitespace()
            .next()
            .unwrap_or("")
            .to_lowercase();
        if first.is_empty() {
            let keys = SEASON_IDS.join(", ");
            let _ = bot
                .send_html(
                    message.chat.id,
                    format!(
                        "Использование: <code>/set_season [id|off]</code>\nДоступные: <code>{keys}</code>"
                    ),
                )
                .await;
            return;
        }
        first
    };

    if season_id == "off" {
        let mut fields = serde_json::Map::new();
        fields.insert("active".to_string(), json!(false));
        let _ = state.db.update_doc("bot_settings/season", fields).await;
        state.cache.delete("current_season");
        let _ = bot
            .send_html(message.chat.id, "🛑 <b>Сезонный режим отключен.</b>")
            .await;
        return;
    }

    let Some(mut new_cfg) = season_template(&season_id) else {
        let _ = bot
            .send_html(message.chat.id, "❌ Шаблон не найден.")
            .await;
        return;
    };

    new_cfg["active"] = json!(true);
    new_cfg["end_time"] = json!(now_secs() as i64 + 86400 * 30);
    let _ = state
        .db
        .set_doc("bot_settings/season", new_cfg.clone(), false)
        .await;
    state.cache.delete("current_season");

    let name = new_cfg["name"].as_str().unwrap_or("");
    let _ = bot
        .send_message(SendMessageParams::new(
            message.chat.id,
            format!("✅ <b>Сезон '{season_id}' ({name}) активирован!</b>"),
        ))
        .await;
}

/// Принудительная ротация сезона (только для создателя).
pub async fn cmd_force_season_rotate(
    state: &Arc<AppState>,
    bot: &BotClient,
    message: &Message,
    raw_args: &str,
) {
    let Some(user) = &message.from else { return };
    if user.id != state.config.creator_id && !state.config.creator_ids.contains(&user.id) {
        return;
    }
    let first = raw_args
        .split_whitespace()
        .next()
        .unwrap_or("")
        .to_lowercase();
    let target_season = if season_template(&first).is_some() {
        first
    } else {
        "new_year_prep".to_string()
    };
    let wipe_banks = !matches!(target_season.as_str(), "cozy_autumn" | "analog_horror");
    let full_reset = target_season == "new_year_prep";
    let res = perform_season_transition(
        state,
        &target_season,
        true,
        Some(wipe_banks),
        30,
        Some(true),
        Some(full_reset),
    )
    .await;
    let _ = bot
        .send_html(
            message.chat.id,
            format!("✅ Принудительная ротация на {target_season} выполнена: {res}"),
        )
        .await;
}

/// Полный сброс всех балансов, банков, кланов с сохранением дикторов.
pub async fn cmd_hard_wipe(state: &Arc<AppState>, bot: &BotClient, message: &Message) {
    let Some(user) = &message.from else { return };
    if user.id != state.config.creator_id && !state.config.creator_ids.contains(&user.id) {
        return;
    }
    let msg = bot
        .send_html(
            message.chat.id,
            "🔄 <i>Выполняю полный вайп экономики (банки, балансы, кланы, карты; дикторы сохраняются)...</i>",
        )
        .await
        .ok();
    let (users, banks, clans) = execute_full_economy_wipe(state, true, true, true).await;
    let done_txt = format!(
        "✅ <b>Полный вайп завершен!</b>\n👤 Игроков: <b>{users}</b>\n🏛️ Банков удалено: <b>{banks}</b>\n🛡 Кланов: <b>{clans}</b>\n🖤🐇 Дикторы сохранены."
    );
    if let Some(m) = msg {
        let _ = bot
            .edit_message_text(kazik_tg::EditMessageTextParams::new(
                message.chat.id,
                m.message_id,
                done_txt,
            ))
            .await;
    } else {
        let _ = bot.send_html(message.chat.id, done_txt).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn glitch_preserves_html_tags() {
        let cfg = json!({ "active": true, "glitch_chance": 1.0 });
        let html = "<b>Привет</b> <code>/balance</code> <i>мир</i>";
        for _ in 0..50 {
            let out = apply_glitch_with_cfg(html, &cfg);
            assert!(out.contains("<b>") && out.contains("</b>"));
            assert!(out.contains("<code>") && out.contains("</code>"));
            assert!(out.contains("<i>") && out.contains("</i>"));
        }
    }
}
