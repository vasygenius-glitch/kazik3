use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use kazik_core::runtime::{create_health_router, RuntimeStatus, TaskSupervisor};
use kazik_core::v2::web_routes::attach_v2_routes;
use kazik_core::{AppState, Config, Dispatcher};
use kazik_db::{init_db, GlobalCache, UserManager};
use kazik_tg::{BotClient, BotCommand, MenuButton};
use tracing::{error, info, warn};

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
        )
        .init();

    let config = Config::from_env()?;
    let db = init_db(
        &config.db_backend,
        &config.local_db_path,
        &config.firebase_key_path,
        config.firebase_json.as_deref(),
    )?;

    let user_mgr = Arc::new(UserManager::new(Arc::clone(&db)));
    let cache = Arc::new(GlobalCache::new(60.0, 4096));
    let supervisor = Arc::new(TaskSupervisor::new(1.0, 60.0));
    let runtime_status = Arc::new(RuntimeStatus::new(Arc::clone(&supervisor)));

    let (bot, me) = BotClient::connect_with_fallback(
        &config.bot_token,
        config.telegram_api_url.as_deref(),
        Duration::from_secs(config.api_timeout_seconds),
        Duration::from_secs(config.api_connect_timeout_seconds),
        Duration::from_secs_f64(config.api_retry_delay_seconds),
    )
    .await?;

    info!(
        "Подключено к Telegram: @{} (via {})",
        me.username.as_deref().unwrap_or("bot"),
        bot.base_url()
    );

    let bot = Arc::new(bot);
    let state = Arc::new(AppState::new(
        config.clone(),
        Arc::clone(&bot),
        Arc::clone(&db),
        Arc::clone(&user_mgr),
        Arc::clone(&cache),
        Arc::clone(&runtime_status),
    ));
    *state.bot_username.lock().await = me.username.clone();

    state.v2_links.init(&bot).await;
    if let Err(e) = bot.set_chat_menu_button(MenuButton::commands()).await {
        warn!("set_chat_menu_button failed: {e}");
    }
    let commands = [
        BotCommand {
            command: "v2".into(),
            description: "🍄 Открыть Казик своего чата".into(),
        },
        BotCommand {
            command: "start".into(),
            description: "Главное меню".into(),
        },
        BotCommand {
            command: "help".into(),
            description: "Все команды".into(),
        },
        BotCommand {
            command: "profile".into(),
            description: "Профиль и сыроежки".into(),
        },
        BotCommand {
            command: "bonus".into(),
            description: "Забрать бонус".into(),
        },
        BotCommand {
            command: "work".into(),
            description: "Работа и премия".into(),
        },
        BotCommand {
            command: "crime".into(),
            description: "Криминал и взлом".into(),
        },
        BotCommand {
            command: "shop".into(),
            description: "Магазин и бизнесы".into(),
        },
        BotCommand {
            command: "inv".into(),
            description: "Инвентарь и улучшения".into(),
        },
        BotCommand {
            command: "skills".into(),
            description: "Навыки персонажа".into(),
        },
        BotCommand {
            command: "pets".into(),
            description: "Зоомагазин питомцев".into(),
        },
        BotCommand {
            command: "prestige".into(),
            description: "Система престижа".into(),
        },
        BotCommand {
            command: "bank".into(),
            description: "Банки и вклады".into(),
        },
        BotCommand {
            command: "bank_stats".into(),
            description: "Панель банкира".into(),
        },
        BotCommand {
            command: "clan".into(),
            description: "Кланы и набеги".into(),
        },
        BotCommand {
            command: "debts".into(),
            description: "Мои долги и рейтинг".into(),
        },
        BotCommand {
            command: "bj".into(),
            description: "Блэкджек".into(),
        },
        BotCommand {
            command: "baccarat".into(),
            description: "Баккара".into(),
        },
        BotCommand {
            command: "craps".into(),
            description: "Крапс (кости)".into(),
        },
        BotCommand {
            command: "poker".into(),
            description: "Видеопокер (Jacks or Better)".into(),
        },
        BotCommand {
            command: "cups".into(),
            description: "Наперстки".into(),
        },
        BotCommand {
            command: "rps".into(),
            description: "Камень-Ножницы-Бумага (ИИ)".into(),
        },
        BotCommand {
            command: "jackpot".into(),
            description: "Джекпот (общий банк)".into(),
        },
        BotCommand {
            command: "duel".into(),
            description: "PvP дуэль на кубиках".into(),
        },
        BotCommand {
            command: "crash".into(),
            description: "Краш-Авиатор".into(),
        },
        BotCommand {
            command: "crypto".into(),
            description: "Криптобиржа".into(),
        },
        BotCommand {
            command: "stocks".into(),
            description: "Фондовая биржа".into(),
        },
        BotCommand {
            command: "cases".into(),
            description: "Кейсы карточек свинок".into(),
        },
        BotCommand {
            command: "cards".into(),
            description: "Моя коллекция карт".into(),
        },
        BotCommand {
            command: "forge".into(),
            description: "Кузница карточек".into(),
        },
        BotCommand {
            command: "sets".into(),
            description: "Тематические сеты".into(),
        },
        BotCommand {
            command: "bunker".into(),
            description: "Создать игру Бункер".into(),
        },
        BotCommand {
            command: "bp".into(),
            description: "Боевой пропуск".into(),
        },
        BotCommand {
            command: "quests".into(),
            description: "Ежедневные квесты".into(),
        },
        BotCommand {
            command: "sue".into(),
            description: "Подать иск в суд".into(),
        },
        BotCommand {
            command: "hg_create".into(),
            description: "Создать Голодные Игры".into(),
        },
        BotCommand {
            command: "season".into(),
            description: "Текущий сезон".into(),
        },
        BotCommand {
            command: "top".into(),
            description: "Топ участников чата".into(),
        },
        BotCommand {
            command: "rules".into(),
            description: "Правила чата".into(),
        },
        BotCommand {
            command: "news".into(),
            description: "Новости и обновления".into(),
        },
        BotCommand {
            command: "suggest".into(),
            description: "Отправить идею разработчику".into(),
        },
        BotCommand {
            command: "bug".into(),
            description: "Сообщить о баге".into(),
        },
        BotCommand {
            command: "chats".into(),
            description: "Синхронизация чатов в ЛС".into(),
        },
        BotCommand {
            command: "admin".into(),
            description: "Панель Создателя".into(),
        },
    ];
    if let Err(e) = bot.set_my_commands(&commands).await {
        warn!("set_my_commands failed: {e}");
    }

    state.crash_store.load().await;
    state.battle_pass.load().await;
    tokio::spawn(kazik_core::handlers::creator::check_and_send_pending_actions(
        Arc::clone(&state),
    ));

    // Start background workers
    {
        let st_logs = Arc::clone(&state);
        supervisor
            .start("logs", move || {
                let s = Arc::clone(&st_logs);
                Box::pin(async move {
                    kazik_core::log_system::flush_logs_worker(s).await;
                })
            })
            .await;
    }
    {
        let st_stats = Arc::clone(&state);
        supervisor
            .start("chat_stats", move || {
                let s = Arc::clone(&st_stats);
                Box::pin(async move {
                    kazik_core::handlers::chat_stats::flush_stats_task(s).await;
                })
            })
            .await;
    }
    {
        let st_weekly = Arc::clone(&state);
        supervisor
            .start("weekly_stats", move || {
                let s = Arc::clone(&st_weekly);
                Box::pin(async move {
                    kazik_core::handlers::chat_stats::weekly_reset_task(s).await;
                })
            })
            .await;
    }
    {
        let st_alerts = Arc::clone(&state);
        supervisor
            .start("admin_alerts", move || {
                let s = Arc::clone(&st_alerts);
                Box::pin(async move {
                    kazik_core::admin_logs::admin_alert_worker(s).await;
                })
            })
            .await;
    }
    {
        let st_backups = Arc::clone(&state);
        supervisor
            .start("backups", move || {
                let s = Arc::clone(&st_backups);
                Box::pin(async move {
                    kazik_core::backup_system::backup_database_task(s).await;
                })
            })
            .await;
    }
    {
        let st_seasons = Arc::clone(&state);
        supervisor
            .start("seasons", move || {
                let s = Arc::clone(&st_seasons);
                Box::pin(async move {
                    kazik_core::seasons::season_rotator_task(s).await;
                })
            })
            .await;
    }
    {
        let st_stocks = Arc::clone(&state);
        supervisor
            .start("stocks", move || {
                let s = Arc::clone(&st_stocks);
                Box::pin(async move {
                    kazik_core::handlers::stocks::update_stocks_task(s).await;
                })
            })
            .await;
    }
    {
        let cs = Arc::clone(&state.crash_store);
        supervisor
            .start("crash_flush", move || {
                let store = Arc::clone(&cs);
                Box::pin(async move {
                    loop {
                        tokio::time::sleep(Duration::from_secs(60)).await;
                        store.flush_all().await;
                    }
                })
            })
            .await;
    }
    {
        let um = Arc::clone(&user_mgr);
        supervisor
            .start("user_data", move || {
                let u = Arc::clone(&um);
                Box::pin(async move { u.flush_user_data_task().await })
            })
            .await;
    }
    {
        let st_sweep = Arc::clone(&state);
        supervisor
            .start("sweep_stale_maps", move || {
                let st = Arc::clone(&st_sweep);
                Box::pin(async move {
                    loop {
                        tokio::time::sleep(Duration::from_secs(600)).await;
                        st.sweep_stale_maps();
                    }
                })
            })
            .await;
    }
    runtime_status.set_ready(true);

    // Start HTTP server (/health, /ready, /cards, /app/)
    let health_router = create_health_router(Arc::clone(&runtime_status), &config.assets_root);
    let app_router = attach_v2_routes(health_router, Arc::clone(&state));
    let addr: SocketAddr = format!("{}:{}", config.web_server_host, config.port).parse()?;
    let listener = tokio::net::TcpListener::bind(addr).await?;
    info!("HTTP/Health server listening on http://{addr}");
    tokio::spawn(async move {
        if let Err(e) = axum::serve(listener, app_router).await {
            error!("HTTP server error: {e}");
        }
    });

    if let Err(e) = bot.delete_webhook(config.drop_pending_updates).await {
        warn!("deleteWebhook failed: {e}");
    }

    let dispatcher = Arc::new(Dispatcher::new(Arc::clone(&state)));
    let mut offset: i64 = 0;

    let shutdown = tokio::signal::ctrl_c();
    tokio::pin!(shutdown);

    info!("Polling loop started...");
    loop {
        tokio::select! {
            _ = &mut shutdown => {
                info!("Получен сигнал остановки (Ctrl+C)...");
                break;
            }
            res = bot.get_updates(offset, 20, &["message", "callback_query"]) => {
                match res {
                    Ok(updates) => {
                        for upd in updates {
                            offset = offset.max(upd.update_id + 1);
                            let disp = Arc::clone(&dispatcher);
                            tokio::spawn(async move {
                                disp.handle_update(upd).await;
                            });
                        }
                    }
                    Err(e) => {
                        warn!("getUpdates error: {e}");
                        tokio::time::sleep(Duration::from_secs(2)).await;
                    }
                }
            }
        }
    }

    runtime_status.set_ready(false);
    supervisor.stop().await;
    kazik_core::handlers::chat_stats::flush_stats_now(&state).await;
    state.crash_store.flush_all().await;
    state.battle_pass.save().await;
    let quota_hit = user_mgr.flush_user_data().await;
    if quota_hit || user_mgr.dirty_len() > 0 {
        error!("Exited with unsaved profiles: {}", user_mgr.dirty_len());
    }
    info!("Бот корректно остановлен.");
    Ok(())
}
