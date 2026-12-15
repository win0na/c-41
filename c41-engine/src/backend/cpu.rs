//! CPU reference backend.

use super::{
    BackendCapabilities, BackendError, BufferFormat, BufferHandle, BufferSpec, ComputeBackend,
    PassDescriptor, PassKind, PassScope, SubmissionHandle, SubmissionStatus,
};
use crate::frame::PixelRect;
use crate::tone;
use std::collections::HashMap;
use std::sync::Mutex;

const CPU_MAX_TILE_BYTES: usize = 128 * 1024 * 1024;

struct CpuBuffer {
    spec: BufferSpec,
    data: Vec<f32>,
}

struct CpuSubmission {
    status: SubmissionStatus,
    result: Result<(), BackendError>,
}

struct State {
    next_buffer: u64,
    next_submission: u64,
    buffers: HashMap<BufferHandle, CpuBuffer>,
    submissions: HashMap<SubmissionHandle, CpuSubmission>,
}

/// Reference CPU backend implementing every pass the engine supports.
pub struct CpuBackend {
    state: Mutex<State>,
}

impl Default for CpuBackend {
    fn default() -> Self {
        Self::new()
    }
}

impl CpuBackend {
    /// Creates an empty CPU backend.
    pub fn new() -> Self {
        Self {
            state: Mutex::new(State {
                next_buffer: 1,
                next_submission: 1,
                buffers: HashMap::new(),
                submissions: HashMap::new(),
            }),
        }
    }

    fn capabilities_value() -> BackendCapabilities {
        BackendCapabilities {
            name: "cpu-reference".to_string(),
            supported: vec![PassKind::BaseTone],
            max_tile_bytes: CPU_MAX_TILE_BYTES,
            deterministic: true,
        }
    }
}

impl ComputeBackend for CpuBackend {
    fn capabilities(&self) -> BackendCapabilities {
        Self::capabilities_value()
    }

    fn create_buffer(&self, spec: BufferSpec) -> Result<BufferHandle, BackendError> {
        spec.size
            .validate()
            .map_err(|error| BackendError::InvalidDescriptor(error.to_string()))?;
        let samples = spec.sample_count().ok_or_else(|| {
            BackendError::ResourceLimit("buffer sample count overflows".to_string())
        })?;
        let bytes = spec
            .byte_len()
            .ok_or_else(|| BackendError::ResourceLimit("buffer byte size overflows".to_string()))?;
        if bytes > CPU_MAX_TILE_BYTES {
            return Err(BackendError::ResourceLimit(format!(
                "buffer of {bytes} bytes exceeds {CPU_MAX_TILE_BYTES}"
            )));
        }
        let mut state = self.state.lock().expect("cpu backend lock");
        let handle = BufferHandle(state.next_buffer);
        state.next_buffer += 1;
        state.buffers.insert(
            handle,
            CpuBuffer {
                spec,
                data: vec![0.0; samples],
            },
        );
        Ok(handle)
    }

    fn destroy_buffer(&self, buffer: BufferHandle) -> Result<(), BackendError> {
        let mut state = self.state.lock().expect("cpu backend lock");
        state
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
        let mut state = self.state.lock().expect("cpu backend lock");
        let target = state
            .buffers
            .get_mut(&buffer)
            .ok_or(BackendError::InvalidBuffer(buffer))?;
        write_region(target, region, data)
    }

    fn read_buffer(
        &self,
        buffer: BufferHandle,
        region: Option<PixelRect>,
    ) -> Result<Vec<f32>, BackendError> {
        let state = self.state.lock().expect("cpu backend lock");
        let source = state
            .buffers
            .get(&buffer)
            .ok_or(BackendError::InvalidBuffer(buffer))?;
        read_region(source, region)
    }

    fn submit(&self, pass: PassDescriptor) -> Result<SubmissionHandle, BackendError> {
        if !self.supports(pass.kind) {
            return Err(BackendError::UnsupportedPass(pass.kind));
        }
        pass.validate_geometry()?;
        if pass.parameters.scope != PassScope::Global {
            return Err(BackendError::InvalidDescriptor(format!(
                "pass {} requires global scope",
                pass.kind.name()
            )));
        }
        let mut state = self.state.lock().expect("cpu backend lock");
        let output_spec = {
            let output = state
                .buffers
                .get(&pass.output)
                .ok_or(BackendError::InvalidBuffer(pass.output))?;
            output.spec
        };
        let expected_size = crate::frame::PixelSize::new(pass.tile.width, pass.tile.height);
        if output_spec.size != expected_size {
            return Err(BackendError::InvalidDescriptor(format!(
                "output buffer is {}x{}, tile is {}x{}",
                output_spec.size.width, output_spec.size.height, pass.tile.width, pass.tile.height
            )));
        }
        let primary = *pass.inputs.first().ok_or_else(|| {
            BackendError::InvalidDescriptor("pass has no input buffer".to_string())
        })?;
        let input_spec = {
            let input = state
                .buffers
                .get(&primary)
                .ok_or(BackendError::InvalidBuffer(primary))?;
            input.spec
        };
        let expected_input =
            crate::frame::PixelSize::new(pass.input_region.width, pass.input_region.height);
        if input_spec.size != expected_input {
            return Err(BackendError::InvalidDescriptor(format!(
                "input buffer is {}x{}, input region is {}x{}",
                input_spec.size.width,
                input_spec.size.height,
                pass.input_region.width,
                pass.input_region.height
            )));
        }

        let result = match pass.kind {
            PassKind::BaseTone => execute_base_tone(&mut state, &pass, &input_spec, &output_spec),
            kind => Err(BackendError::UnsupportedPass(kind)),
        };

        let handle = SubmissionHandle(state.next_submission);
        state.next_submission += 1;
        let (status, stored) = match &result {
            Ok(()) => (SubmissionStatus::Complete, Ok(())),
            Err(error) => (
                SubmissionStatus::Failed(error.to_string()),
                Err(error.clone()),
            ),
        };
        state.submissions.insert(
            handle,
            CpuSubmission {
                status,
                result: stored,
            },
        );
        Ok(handle)
    }

    fn status(&self, submission: SubmissionHandle) -> Result<SubmissionStatus, BackendError> {
        let state = self.state.lock().expect("cpu backend lock");
        state
            .submissions
            .get(&submission)
            .map(|entry| entry.status.clone())
            .ok_or(BackendError::InvalidSubmission(submission))
    }

    fn complete(&self, submission: SubmissionHandle) -> Result<(), BackendError> {
        let state = self.state.lock().expect("cpu backend lock");
        let entry = state
            .submissions
            .get(&submission)
            .ok_or(BackendError::InvalidSubmission(submission))?;
        entry.result.clone()
    }

    fn cancel(&self, submission: SubmissionHandle) -> Result<(), BackendError> {
        let mut state = self.state.lock().expect("cpu backend lock");
        let entry = state
            .submissions
            .get_mut(&submission)
            .ok_or(BackendError::InvalidSubmission(submission))?;
        match entry.status {
            SubmissionStatus::Pending | SubmissionStatus::Running => {
                entry.status = SubmissionStatus::Cancelled;
                entry.result = Err(BackendError::Cancelled);
            }
            _ => {}
        }
        Ok(())
    }
}

fn execute_base_tone(
    state: &mut State,
    pass: &PassDescriptor,
    input_spec: &BufferSpec,
    output_spec: &BufferSpec,
) -> Result<(), BackendError> {
    let primary = pass.inputs[0];
    if input_spec.format != BufferFormat::RgbF32 {
        return Err(BackendError::InvalidDescriptor(format!(
            "base tone needs rgb-f32 input, got {}",
            input_spec.format.name()
        )));
    }
    if output_spec.format != BufferFormat::RgbF32 {
        return Err(BackendError::InvalidDescriptor(format!(
            "base tone needs rgb-f32 output, got {}",
            output_spec.format.name()
        )));
    }
    if pass.inputs.len() != 1 {
        return Err(BackendError::InvalidDescriptor(
            "base tone takes one input buffer".to_string(),
        ));
    }
    let input_len = state.buffers[&primary].data.len();
    if input_len == 0 || !input_len.is_multiple_of(3) {
        return Err(BackendError::Execution {
            pass: PassKind::BaseTone,
            message: "input buffer is not RGB".to_string(),
        });
    }
    let exposure = pass.parameters.settings.tone.exposure;
    let input = &state.buffers[&primary].data;
    let mut output = Vec::with_capacity(input_len);
    for pixel in input.as_chunks::<3>().0 {
        let mapped = tone::apply_exposure_pixel([pixel[0], pixel[1], pixel[2]], exposure);
        output.extend_from_slice(&mapped);
    }
    if let Some(target) = state.buffers.get_mut(&pass.output) {
        target.data = output;
        Ok(())
    } else {
        Err(BackendError::InvalidBuffer(pass.output))
    }
}

fn write_region(
    target: &mut CpuBuffer,
    region: Option<PixelRect>,
    data: &[f32],
) -> Result<(), BackendError> {
    let channels = target.spec.format.channels();
    let region = match region {
        Some(region) => region,
        None => PixelRect::full(target.spec.size),
    };
    region
        .validate_in(target.spec.size)
        .map_err(|error| BackendError::InvalidDescriptor(error.to_string()))?;
    let expected = region
        .width
        .checked_mul(region.height)
        .and_then(|pixels| usize::try_from(pixels).ok())
        .and_then(|pixels| pixels.checked_mul(channels))
        .ok_or_else(|| BackendError::InvalidDescriptor("region overflows".to_string()))?;
    if data.len() != expected {
        return Err(BackendError::InvalidDescriptor(format!(
            "write needs {expected} samples, got {}",
            data.len()
        )));
    }
    let row_len = region.width as usize * channels;
    let buf_width = target.spec.size.width as usize;
    for row in 0..region.height as usize {
        let source_start = row * row_len;
        let dest_start = ((region.y as usize + row) * buf_width + region.x as usize) * channels;
        target.data[dest_start..dest_start + row_len]
            .copy_from_slice(&data[source_start..source_start + row_len]);
    }
    Ok(())
}

fn read_region(source: &CpuBuffer, region: Option<PixelRect>) -> Result<Vec<f32>, BackendError> {
    let channels = source.spec.format.channels();
    let region = match region {
        Some(region) => region,
        None => PixelRect::full(source.spec.size),
    };
    region
        .validate_in(source.spec.size)
        .map_err(|error| BackendError::InvalidDescriptor(error.to_string()))?;
    let row_len = region.width as usize * channels;
    let buf_width = source.spec.size.width as usize;
    let mut out = Vec::with_capacity(row_len * region.height as usize);
    for row in 0..region.height as usize {
        let start = ((region.y as usize + row) * buf_width + region.x as usize) * channels;
        out.extend_from_slice(&source.data[start..start + row_len]);
    }
    Ok(out)
}
