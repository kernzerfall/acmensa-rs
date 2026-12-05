use chrono::{DateTime, Datelike, Duration, FixedOffset, Weekday};
use clap::Parser;

#[cfg(feature = "json")]
use std::path::PathBuf;

#[cfg(feature = "json-schema")]
use libacmensa::scrape::DayData;

use crate::args::{MenuDate, Verb};

mod pretty_print;
#[cfg(debug_assertions)]
const DEF_LOG_LEVEL: &str = "info";

#[cfg(not(debug_assertions))]
const DEF_LOG_LEVEL: &str = "warn";

const ENV_LOG_LEVEL: &str = "RUST_LOG";

const STDOUT_DATE_FMT: &str = "%d.%m.%Y";

/// Date format of the `msp_day` query parameter
const QUERY_DATE_FMT: &str = "%Y-%m-%d";

#[cfg(feature = "json")]
const JSON_NAME_DATE_FMT: &str = "%Y%m%d.json";

use pretty_print::*;

pub(crate) mod args;

#[derive(Debug, Clone)]
struct DateCtx {
    pub utc2: FixedOffset,
    pub now: DateTime<FixedOffset>,
    pub day_n: u32,

    pub first_avail_date: DateTime<FixedOffset>,
    pub last_avail_date: DateTime<FixedOffset>,
}

async fn handle_menu(
    args: &args::Args,
    opts: &args::MenuOpts,
    datectx: &DateCtx,
) -> anyhow::Result<()> {
    let DateCtx {
        utc2: utc1,
        now,
        day_n,
        first_avail_date,
        last_avail_date,
    } = *datectx;

    let date = if let Some(date) = opts.date {
        if [Weekday::Sat, Weekday::Sun].contains(&date.weekday()) {
            log::error!("requested date falls in a weekend");
            panic!();
        }

        let date = date
            .and_time(chrono::NaiveTime::from_hms_opt(0, 0, 0).unwrap())
            .and_local_timezone(utc1)
            .unwrap();

        if date > last_avail_date || date < first_avail_date {
            log::error!("requested date falls outside available data range");
            panic!();
        }

        date
    } else if opts.day == MenuDate::Today {
        if [Weekday::Sat, Weekday::Sun].contains(&now.weekday()) {
            log::error!("requested date falls in a weekend");
            panic!();
        }

        now
    } else {
        // Friday or weekend -> next Monday
        let next_day = if day_n >= 5 {
            first_avail_date + Duration::days(7)
        } else {
            now + Duration::days(1)
        };
        log::info!("Next day is {}", next_day.format(STDOUT_DATE_FMT));

        next_day
    };

    let result_day = libacmensa::scrape::get_day(
        &args.mensa.url_name(),
        &date.format(QUERY_DATE_FMT).to_string(),
        args.english || opts.english,
    )
    .await?
    .sorted();
    let result_day = &result_day;

    #[cfg(feature = "json")]
    if opts.json {
        println!("{}", serde_json::to_string_pretty(&result_day)?);
    } else {
        pretty_print_all(result_day, opts).await;
    }

    #[cfg(not(feature = "json"))]
    pretty_print_all(result_day, opts).await;

    Ok(())
}

#[cfg(feature = "json")]
async fn handle_export(
    args: &args::Args,
    opts: &args::ExportOpts,
    datectx: &DateCtx,
) -> anyhow::Result<()> {
    let first_avail_date = datectx.first_avail_date;
    let outdir = opts.output.clone().unwrap_or(PathBuf::from("./"));

    for i in (0..5).chain(7..12) {
        let date = first_avail_date + Duration::days(i);
        let day = libacmensa::scrape::get_day(
            &args.mensa.url_name(),
            &date.format(QUERY_DATE_FMT).to_string(),
            args.english,
        )
        .await?
        .sorted();

        std::fs::write(
            outdir.join(format!("{}", date.format(JSON_NAME_DATE_FMT))),
            serde_json::to_string_pretty(&day).unwrap_or("{}".to_string()),
        )?;
    }

    Ok(())
}

#[cfg(feature = "json-schema")]
async fn handle_schema() -> anyhow::Result<()> {
    println!("{}", DayData::schema()?);
    Ok(())
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    if std::env::var(ENV_LOG_LEVEL).is_err() {
        unsafe { std::env::set_var(ENV_LOG_LEVEL, DEF_LOG_LEVEL) };
    }
    pretty_env_logger::init();

    let args = args::Args::parse();

    let utc2 = chrono::FixedOffset::east_opt(7200).unwrap();
    let now = chrono::Utc::now()
        .with_timezone(&utc2)
        .with_time(chrono::NaiveTime::from_hms_opt(0, 0, 0).unwrap())
        .unwrap();

    let day_n = now.weekday().number_from_monday();

    let first_avail_date = now - chrono::Duration::days((day_n - 1) as i64);
    let last_avail_date =
        now + chrono::Duration::days((13 - day_n) as i64) - chrono::Duration::milliseconds(1);

    log::info!("Today is: {}", now.format(STDOUT_DATE_FMT));
    log::info!(
        "Available date range: {} -- {}",
        first_avail_date.format(STDOUT_DATE_FMT),
        last_avail_date.format(STDOUT_DATE_FMT)
    );

    let datectx = &DateCtx {
        utc2,
        now,
        day_n,
        first_avail_date,
        last_avail_date,
    };

    match args.verb {
        Verb::Menu(ref menu_opts) => handle_menu(&args, menu_opts, datectx).await?,
        #[cfg(feature = "json")]
        Verb::Export(ref menu_opts) => handle_export(&args, menu_opts, datectx).await?,
        Verb::Times => todo!(),
        #[cfg(feature = "json-schema")]
        Verb::Schema => handle_schema().await?,
    };

    return Ok(());
}
