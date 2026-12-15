use c41_engine::backend::{
    BackendCapabilities, BackendError, BufferFormat, BufferHandle, BufferSpec, ComputeBackend,
    CpuBackend, PassDescriptor, PassKind, PassParameters, PassScope, SubmissionHandle,
    SubmissionStatus,
};
use c41_engine::frame::{PixelRect, PixelSize};
use c41_engine::pipeline::Stage;
use c41_engine::settings::RenderSettings;
use c41_engine::tone;
use std::collections::HashMap;
use std::sync::Arc;
use std::sync::Mutex;

fn settings_with_exposure(exposure: f32) -> Arc<RenderSettings> {
    let mut settings = RenderSettings::default();
    settings.tone.exposure = exposure;
    Arc::new(settings)
}

fn base_tone_pass(
    settings: Arc<RenderSettings>,
    full_size: PixelSize,
    input: BufferHandle,
    output: BufferHandle,
) -> PassDescriptor {
    PassDescriptor {
        stage: Stage::BaseTone,
        kind: PassKind::BaseTone,
        full_size,
        tile: PixelRect::full(full_size),
        input_region: PixelRect::full(full_size),
        inputs: vec![input],
        output,
        parameters: PassParameters {
            settings,
            scope: PassScope::Global,
        },
    }
}

#[test]
fn cpu_buffer_roundtrip_and_regions() {
    let backend = CpuBackend::new();
    let spec = BufferSpec {
        size: PixelSize::new(3, 2),
        format: BufferFormat::RgbF32,
    };
    let buffer = backend.create_buffer(spec).unwrap();
    let data: Vec<f32> = (0..18).map(|value| value as f32).collect();
    backend.write_buffer(buffer, None, &data).unwrap();
    assert_eq!(backend.read_buffer(buffer, None).unwrap(), data);

    let region = PixelRect::new(1, 1, 2, 1);
    let row = backend.read_buffer(buffer, Some(region)).unwrap();
    assert_eq!(row, vec![12.0, 13.0, 14.0, 15.0, 16.0, 17.0]);

    let patch = vec![90.0, 91.0, 92.0, 93.0, 94.0, 95.0];
    backend.write_buffer(buffer, Some(region), &patch).unwrap();
    assert_eq!(backend.read_buffer(buffer, Some(region)).unwrap(), patch);
    assert_eq!(backend.read_buffer(buffer, None).unwrap()[12], 90.0);

    assert!(matches!(
        backend.write_buffer(buffer, None, &[0.0; 3]),
        Err(BackendError::InvalidDescriptor(_))
    ));
    assert!(matches!(backend.destroy_buffer(buffer), Ok(())));
    assert_eq!(
        backend.destroy_buffer(buffer),
        Err(BackendError::InvalidBuffer(buffer))
    );
}

#[test]
fn cpu_executes_base_tone_and_reports_errors() {
    let backend = CpuBackend::new();
    let input = backend
        .create_buffer(BufferSpec {
            size: PixelSize::new(2, 2),
            format: BufferFormat::RgbF32,
        })
        .unwrap();
    let output = backend
        .create_buffer(BufferSpec {
            size: PixelSize::new(2, 2),
            format: BufferFormat::RgbF32,
        })
        .unwrap();
    let pixel = [0.25f32, 0.5, 1.0];
    let data: Vec<f32> = pixel.iter().copied().cycle().take(12).collect();
    backend.write_buffer(input, None, &data).unwrap();

    let settings = settings_with_exposure(1.0);
    let pass = base_tone_pass(settings.clone(), PixelSize::new(2, 2), input, output);
    let submission = backend.submit(pass.clone()).unwrap();
    assert_eq!(
        backend.status(submission).unwrap(),
        SubmissionStatus::Complete
    );
    backend.complete(submission).unwrap();
    let mapped = backend.read_buffer(output, None).unwrap();
    for (before, after) in data.iter().zip(&mapped) {
        let expected = tone::apply_exposure_pixel([*before; 3], 1.0)[0];
        assert!((expected - *after).abs() < 1.0e-6, "{before} -> {after}");
    }
    assert!((mapped[0] - 0.5).abs() < 1.0e-6);
    assert!((mapped[2] - 2.0).abs() < 1.0e-6);

    // Cancel after completion is a no-op.
    backend.cancel(submission).unwrap();
    assert_eq!(
        backend.status(submission).unwrap(),
        SubmissionStatus::Complete
    );

    let unsupported = PassDescriptor {
        kind: PassKind::FilmInvert,
        ..pass.clone()
    };
    assert_eq!(
        backend.submit(unsupported),
        Err(BackendError::UnsupportedPass(PassKind::FilmInvert))
    );

    let out_of_bounds = PassDescriptor {
        tile: PixelRect::new(1, 1, 2, 2),
        ..pass.clone()
    };
    assert!(matches!(
        backend.submit(out_of_bounds),
        Err(BackendError::InvalidDescriptor(_))
    ));

    let non_global = PassDescriptor {
        parameters: PassParameters {
            settings: settings.clone(),
            scope: PassScope::Local { index: 0 },
        },
        ..pass.clone()
    };
    assert!(matches!(
        backend.submit(non_global),
        Err(BackendError::InvalidDescriptor(_))
    ));

    let missing = PassDescriptor {
        output: BufferHandle(9999),
        ..pass
    };
    assert_eq!(
        backend.submit(missing),
        Err(BackendError::InvalidBuffer(BufferHandle(9999)))
    );

    assert!(matches!(
        backend.create_buffer(BufferSpec {
            size: PixelSize::new(20_000, 20_000),
            format: BufferFormat::RgbF32,
        }),
        Err(BackendError::ResourceLimit(_))
    ));
    assert_eq!(
        backend.status(SubmissionHandle(9999)),
        Err(BackendError::InvalidSubmission(SubmissionHandle(9999)))
    );
}

struct MirrorBackend {
    state: Mutex<MirrorState>,
}

struct MirrorState {
    next_buffer: u64,
    next_submission: u64,
    buffers: HashMap<BufferHandle, (BufferSpec, Vec<f32>)>,
    submissions: HashMap<SubmissionHandle, SubmissionStatus>,
}

impl MirrorBackend {
    fn new() -> Self {
        Self {
            state: Mutex::new(MirrorState {
                next_buffer: 1,
                next_submission: 1,
                buffers: HashMap::new(),
                submissions: HashMap::new(),
            }),
        }
    }
}

impl ComputeBackend for MirrorBackend {
    fn capabilities(&self) -> BackendCapabilities {
        CpuBackend::new().capabilities()
    }

    fn create_buffer(&self, spec: BufferSpec) -> Result<BufferHandle, BackendError> {
        let samples = spec
            .sample_count()
            .ok_or_else(|| BackendError::ResourceLimit("overflow".to_string()))?;
        let mut state = self.state.lock().unwrap();
        let handle = BufferHandle(state.next_buffer);
        state.next_buffer += 1;
        state.buffers.insert(handle, (spec, vec![0.0; samples]));
        Ok(handle)
    }

    fn destroy_buffer(&self, buffer: BufferHandle) -> Result<(), BackendError> {
        self.state
            .lock()
            .unwrap()
            .buffers
            .remove(&buffer)
            .map(|_| ())
            .ok_or(BackendError::InvalidBuffer(buffer))
    }

    fn write_buffer(
        &self,
        buffer: BufferHandle,
        region: Option<PixelRect>,
        data: &[f32],
    ) -> Result<(), BackendError> {
        let mut state = self.state.lock().unwrap();
        let (spec, stored) = state
            .buffers
            .get_mut(&buffer)
            .ok_or(BackendError::InvalidBuffer(buffer))?;
        if region.is_some() {
            return Err(BackendError::InvalidDescriptor(
                "mirror backend writes full buffers".to_string(),
            ));
        }
        if stored.len() != data.len() {
            return Err(BackendError::InvalidDescriptor(
                "sample count mismatch".to_string(),
            ));
        }
        stored.copy_from_slice(data);
        let _ = spec;
        Ok(())
    }

    fn read_buffer(
        &self,
        buffer: BufferHandle,
        region: Option<PixelRect>,
    ) -> Result<Vec<f32>, BackendError> {
        let state = self.state.lock().unwrap();
        let (_, stored) = state
            .buffers
            .get(&buffer)
            .ok_or(BackendError::InvalidBuffer(buffer))?;
        if region.is_some() {
            return Err(BackendError::InvalidDescriptor(
                "mirror backend reads full buffers".to_string(),
            ));
        }
        Ok(stored.clone())
    }

    fn submit(&self, pass: PassDescriptor) -> Result<SubmissionHandle, BackendError> {
        if pass.kind != PassKind::BaseTone {
            return Err(BackendError::UnsupportedPass(pass.kind));
        }
        pass.validate_geometry()?;
        let mut state = self.state.lock().unwrap();
        let input = state
            .buffers
            .get(&pass.inputs[0])
            .ok_or(BackendError::InvalidBuffer(pass.inputs[0]))?
            .1
            .clone();
        let exposure = pass.parameters.settings.tone.exposure;
        let mapped: Vec<f32> = input
            .as_chunks::<3>()
            .0
            .iter()
            .flat_map(|pixel| tone::apply_exposure_pixel([pixel[0], pixel[1], pixel[2]], exposure))
            .collect();
        let output = state
            .buffers
            .get_mut(&pass.output)
            .ok_or(BackendError::InvalidBuffer(pass.output))?;
        output.1 = mapped;
        let handle = SubmissionHandle(state.next_submission);
        state.next_submission += 1;
        state.submissions.insert(handle, SubmissionStatus::Complete);
        Ok(handle)
    }

    fn status(&self, submission: SubmissionHandle) -> Result<SubmissionStatus, BackendError> {
        self.state
            .lock()
            .unwrap()
            .submissions
            .get(&submission)
            .cloned()
            .ok_or(BackendError::InvalidSubmission(submission))
    }

    fn complete(&self, submission: SubmissionHandle) -> Result<(), BackendError> {
        match self.status(submission)? {
            SubmissionStatus::Complete => Ok(()),
            SubmissionStatus::Cancelled => Err(BackendError::Cancelled),
            other => Err(BackendError::Execution {
                pass: PassKind::BaseTone,
                message: format!("submission status {other:?}"),
            }),
        }
    }

    fn cancel(&self, submission: SubmissionHandle) -> Result<(), BackendError> {
        let mut state = self.state.lock().unwrap();
        let status = state
            .submissions
            .get_mut(&submission)
            .ok_or(BackendError::InvalidSubmission(submission))?;
        if !matches!(status, SubmissionStatus::Complete) {
            *status = SubmissionStatus::Cancelled;
        }
        Ok(())
    }
}

#[test]
fn cpu_and_alternate_backends_agree() {
    let cpu = CpuBackend::new();
    let mirror = MirrorBackend::new();
    let size = PixelSize::new(4, 3);
    let data: Vec<f32> = (0..36).map(|index| (index as f32) / 36.0).collect();
    let settings = settings_with_exposure(-0.75);

    let mut outputs = Vec::new();
    for backend in [&cpu as &dyn ComputeBackend, &mirror as &dyn ComputeBackend] {
        let input = backend
            .create_buffer(BufferSpec {
                size,
                format: BufferFormat::RgbF32,
            })
            .unwrap();
        let output = backend
            .create_buffer(BufferSpec {
                size,
                format: BufferFormat::RgbF32,
            })
            .unwrap();
        backend.write_buffer(input, None, &data).unwrap();
        let pass = base_tone_pass(settings.clone(), size, input, output);
        backend.execute(pass).unwrap();
        outputs.push(backend.read_buffer(output, None).unwrap());
    }
    assert_eq!(outputs[0], outputs[1]);
}

#[test]
fn pending_submission_can_be_cancelled() {
    struct PendingBackend;
    impl ComputeBackend for PendingBackend {
        fn capabilities(&self) -> BackendCapabilities {
            BackendCapabilities {
                name: "pending".to_string(),
                supported: vec![PassKind::BaseTone],
                max_tile_bytes: 1024,
                deterministic: true,
            }
        }
        fn create_buffer(&self, _spec: BufferSpec) -> Result<BufferHandle, BackendError> {
            Ok(BufferHandle(1))
        }
        fn destroy_buffer(&self, _buffer: BufferHandle) -> Result<(), BackendError> {
            Ok(())
        }
        fn write_buffer(
            &self,
            _buffer: BufferHandle,
            _region: Option<PixelRect>,
            _data: &[f32],
        ) -> Result<(), BackendError> {
            Ok(())
        }
        fn read_buffer(
            &self,
            _buffer: BufferHandle,
            _region: Option<PixelRect>,
        ) -> Result<Vec<f32>, BackendError> {
            Ok(Vec::new())
        }
        fn submit(&self, _pass: PassDescriptor) -> Result<SubmissionHandle, BackendError> {
            Ok(SubmissionHandle(7))
        }
        fn status(&self, _submission: SubmissionHandle) -> Result<SubmissionStatus, BackendError> {
            Ok(SubmissionStatus::Pending)
        }
        fn complete(&self, _submission: SubmissionHandle) -> Result<(), BackendError> {
            Err(BackendError::Cancelled)
        }
        fn cancel(&self, _submission: SubmissionHandle) -> Result<(), BackendError> {
            Ok(())
        }
    }
    let backend = PendingBackend;
    let pass = base_tone_pass(
        settings_with_exposure(0.0),
        PixelSize::new(1, 1),
        BufferHandle(1),
        BufferHandle(2),
    );
    let submission = backend.submit(pass).unwrap();
    assert_eq!(
        backend.status(submission).unwrap(),
        SubmissionStatus::Pending
    );
    backend.cancel(submission).unwrap();
    assert_eq!(backend.complete(submission), Err(BackendError::Cancelled));
}
