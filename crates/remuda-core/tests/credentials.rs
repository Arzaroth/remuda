use remuda_core::{Provider, Store, apikey::ApiKey, capture::save_login};

#[test]
fn a_consumer_can_save_and_reopen_a_login_without_the_cli() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    let provider = ApiKey::deepseek();
    let login = || provider.begin_login(false)?.finish(Some("synthetic-key"));
    let store = Store::open(dir.path());
    save_login(&store, &provider, "work", false, login()?)?;
    assert!(save_login(&store, &provider, "duplicate", false, login()?).is_err());

    let reopened = Store::open(dir.path());
    let _lock = reopened.lock()?;
    let entries = reopened.list(provider.id())?;
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].name, "work");
    assert!(entries[0].verified);
    assert_eq!(
        provider.access_token(&entries[0].creds),
        Some("synthetic-key")
    );
    Ok(())
}
