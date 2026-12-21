use super::sample_sampler::SampleOutputRoutes;
use player_audio::Source;
use samplerlib::router::{
    AudioInterface, AudioOutput, Bus, InterfaceId, OutputPlan, OutputState, OutputTarget, Route,
    Router, Routing,
};
use std::{
    hash::{DefaultHasher, Hash, Hasher},
    num::NonZeroU32,
};

pub(super) struct Output {
    router: Router<Source>,
    preferred: u32,
}

impl Output {
    pub(super) fn new(
        source: Source,
        routes: &SampleOutputRoutes,
        preferred: u32,
    ) -> Result<Self, String> {
        let mut output = Self {
            router: Router::new(),
            preferred,
        };
        output.update(routes)?;
        output
            .router
            .start(source)
            .map_err(|e| e.error.to_string())?;
        Ok(output)
    }

    pub(super) fn buffer_frames(&self) -> Option<u32> {
        match self.router.state() {
            OutputState::Playing { buffer_frames, .. } => buffer_frames.map(NonZeroU32::get),
            _ => None,
        }
    }

    pub(super) fn update(&mut self, routes: &SampleOutputRoutes) -> Result<(), String> {
        let devices = self.router.interfaces().map_err(|e| e.to_string())?;
        let plan = plan(routes, &devices, self.preferred)?;
        self.router.set_plan(plan).map_err(|e| e.to_string())
    }
}

// AV media stores CPAL IDs. Match the native router's session ID for that device.
fn interface_id(id: &str) -> Result<InterfaceId, String> {
    let id = id.parse::<cpal::DeviceId>().map_err(|e| e.to_string())?;
    let mut hash = DefaultHasher::new();
    id.hash(&mut hash);
    Ok(InterfaceId(hash.finish()))
}

fn plan(
    routes: &SampleOutputRoutes,
    devices: &[AudioInterface],
    preferred: u32,
) -> Result<OutputPlan, String> {
    let id = routes
        .device_id
        .as_deref()
        .filter(|v| !v.is_empty())
        .map(interface_id)
        .transpose()?;
    let device = devices
        .iter()
        .find(|d| id.map_or(d.is_default, |id| d.id == id))
        .ok_or("Selected output unavailable at 48 kHz")?;
    let starts = [routes.click, routes.guide, routes.track, routes.pad];
    let required = starts
        .into_iter()
        .max()
        .unwrap()
        .checked_add(2)
        .ok_or("Invalid output channel")?;
    let width = device
        .channel_counts
        .iter()
        .copied()
        .filter(|&n| n >= required)
        .min()
        .ok_or("Output has too few channels")?;
    let routing = match (width, starts) {
        (2, _) => Routing::stereo(),
        (8, [0, 2, 4, 6]) => Routing::separate_stereo(),
        _ => {
            let pairs = Bus::ALL
                .into_iter()
                .zip(starts)
                .flat_map(|(bus, channel)| {
                    [
                        Route {
                            bus,
                            channel,
                            left_gain: 1.,
                            right_gain: 0.,
                        },
                        Route {
                            bus,
                            channel: channel + 1,
                            left_gain: 0.,
                            right_gain: 1.,
                        },
                    ]
                })
                .collect();
            Routing::new(width, pairs).map_err(|e| e.to_string())?
        }
    };
    let mut target = OutputTarget::new(device.id, routing);
    target.preferred_buffer_frames = NonZeroU32::new(preferred);
    OutputPlan::new(target, vec![]).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_device_carries_all_four_stereo_buses() {
        let devices = [AudioInterface {
            id: InterfaceId(42),
            name: "Test".into(),
            is_default: true,
            channel_counts: vec![2, 8],
        }];
        let mut routes = SampleOutputRoutes::default();
        assert_eq!(
            plan(&routes, &devices, 128).unwrap().primary().routing,
            Routing::stereo()
        );
        routes.guide = 2;
        routes.track = 4;
        routes.pad = 6;
        let split = plan(&routes, &devices, 256).unwrap();
        assert!(split.fallbacks().is_empty());
        assert_eq!(split.primary().routing, Routing::separate_stereo());
        assert_eq!(
            split.primary().preferred_buffer_frames,
            NonZeroU32::new(256)
        );
        routes.pad = 2;
        let custom = plan(&routes, &devices, 256).unwrap();
        assert_eq!(custom.primary().routing.routes()[6].channel, 2);
        for n in [7, u16::MAX] {
            routes.pad = n;
            assert!(plan(&routes, &devices, 128).is_err());
        }
    }
}
