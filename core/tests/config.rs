use app::AppConfig;
use rentnerproxy_app_runtime::Capability;

#[test]
fn the_bundled_app_config_names_this_app_and_its_data_version() {
    let config = AppConfig::bundled().unwrap();
    assert_eq!(config.id(), "rentnerproxy.greeting");
    assert_eq!(config.data_version(), Some(2));
    // The host greeting column needs the grant that lets the platform filter hosts.
    assert_eq!(
        config.capabilities(),
        [Capability::new("proxy.hosts.read.v1", "proxyHosts")]
    );
}
