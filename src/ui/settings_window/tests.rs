use super::nav::*;
use crate::providers::registry::ProviderKind;
use crate::settings::{ProviderInstance, Settings};

#[test]
fn tab_tags_are_unique() {
    let mut tags = Tab::ALL.iter().map(|tab| tab.tag()).collect::<Vec<_>>();
    tags.sort_unstable();
    tags.dedup();
    assert_eq!(tags.len(), Tab::ALL.len());
    assert_eq!(Tab::Popup.tag(), "customize");
}

#[test]
fn every_sidebar_icon_is_embedded() {
    for tab in Tab::ALL {
        assert!(
            crate::ui::gui::assets::has_asset(tab.color_icon()),
            "{}",
            tab.color_icon()
        );
    }
}

#[test]
fn page_keys_are_unique_per_tab_and_instance() {
    let work = crate::providers::instances::ProviderId::new(ProviderKind::Claude, "claude-work");
    let pages = Tab::ALL
        .iter()
        .copied()
        .map(Page::Root)
        .chain([
            Page::Provider(work),
            Page::Provider(ProviderKind::Claude.into()),
            Page::NoProviders,
        ])
        .collect::<Vec<_>>();
    let keys = pages
        .iter()
        .map(|page| page.key())
        .collect::<std::collections::HashSet<_>>();
    assert_eq!(keys.len(), pages.len());
}

fn instances(mask: u32, extra_claude: bool) -> Vec<ProviderInstance> {
    let mut instances = Settings::default().instances;
    if extra_claude {
        let mut work = ProviderInstance::new(ProviderKind::Claude, "Work");
        work.id = "claude-work".into();
        let index = instances
            .iter()
            .position(|instance| instance.driver == ProviderKind::Claude)
            .unwrap();
        instances.insert(index + 1, work);
    }
    for (index, instance) in instances.iter_mut().enumerate() {
        instance.enabled = mask & (1 << index) != 0;
    }
    instances
}

#[test]
fn provider_nav_keeps_identity_and_order_for_every_enabled_combination() {
    for extra_claude in [false, true] {
        let count = instances(0, extra_claude).len();
        for mask in crate::providers::instances::test_masks(count) {
            let instances = instances(mask, extra_claude);
            let (enabled, disabled, synced) = provider_nav_order(&instances);
            assert!(synced.is_empty());
            let expected: Vec<_> = instances
                .iter()
                .filter(|i| i.enabled)
                .chain(instances.iter().filter(|i| !i.enabled))
                .collect();
            let listed: Vec<_> = enabled.iter().chain(disabled.iter()).copied().collect();
            assert_eq!(listed.len(), expected.len());
            for (item, instance) in listed.into_iter().zip(expected) {
                assert_eq!(item.id, instance.id);
                let enabled_claudes = instances
                    .iter()
                    .filter(|i| i.enabled && i.driver == ProviderKind::Claude)
                    .count();
                assert_eq!(
                    crate::providers::instances::shares_driver(item, &instances),
                    item.driver == ProviderKind::Claude && enabled_claudes > 1
                );
            }
        }
    }
}

#[test]
fn disabled_t3_accounts_join_local_tiles_in_shared_order() {
    let mut items = instances(0, true);
    items[1].t3_id = Some("work".into());
    items[2].t3_id = Some("personal".into());
    for mask in 0..8 {
        for (index, i) in items.iter_mut().take(3).enumerate() {
            i.enabled = mask & (1 << index) != 0;
        }
        let (enabled, disabled, synced) = provider_nav_order(&items);
        assert!(enabled.iter().all(|i| i.enabled && i.t3_id.is_none()));
        assert_eq!(
            synced,
            items[1..3].iter().filter(|i| i.enabled).collect::<Vec<_>>()
        );
        assert_eq!(
            disabled,
            items.iter().filter(|i| !i.enabled).collect::<Vec<_>>()
        );
        assert_eq!(
            first_provider_in_order(&items),
            synced
                .first()
                .or(enabled.first())
                .or(disabled.first())
                .map(|i| i.provider_id())
        );
    }
}

#[test]
fn first_provider_prefers_enabled_nav_order() {
    let mut instances = Settings::default().instances;
    for instance in &mut instances {
        instance.enabled = false;
    }
    assert_eq!(
        first_provider_in_order(&instances),
        Some(instances[0].provider_id())
    );
    instances[2].enabled = true;
    assert_eq!(
        first_provider_in_order(&instances),
        Some(instances[2].provider_id())
    );
    assert_eq!(first_provider_in_order(&[]), None);
    assert!(matches!(first_provider_page(&[]), Page::NoProviders));
}

#[test]
fn picker_navigation_clamps_to_the_filtered_choices() {
    assert_eq!(super::picker_index("down", 0, None), None);
    assert_eq!(super::picker_index("pagedown", 10, None), Some(0));
    assert_eq!(super::picker_index("pagedown", 10, Some(4)), Some(9));
    assert_eq!(super::picker_index("pageup", 10, Some(4)), Some(0));
    assert_eq!(super::picker_index("up", 3, Some(9)), Some(2));
    assert_eq!(super::picker_index("enter", 3, Some(0)), None);
}
