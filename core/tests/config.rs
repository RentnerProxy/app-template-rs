use app::AppConfig;

#[test]
fn the_bundled_app_config_names_this_app_and_its_data_version() {
    let config = AppConfig::bundled().unwrap();
    assert_eq!(config.id(), "rentnerproxy.greeting");
    assert_eq!(config.data_version(), Some(2));
    assert!(config.capabilities().is_empty());
}
