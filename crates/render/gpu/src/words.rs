//! Numbers as the GPU reads them: a run of 32-bit words.

use glam::{Mat3, Mat4, Vec3, Vec4};

#[derive(Debug, Default, Clone)]
pub(crate) struct Words(pub(crate) Vec<u32>);

impl Words {
    pub(crate) fn len(&self) -> u32 {
        u32::try_from(self.0.len()).unwrap_or(u32::MAX)
    }

    pub(crate) fn whole(&mut self, value: u32) -> &mut Self {
        self.0.push(value);
        self
    }

    pub(crate) fn wholes(&mut self, values: impl IntoIterator<Item = u32>) -> &mut Self {
        self.0.extend(values);
        self
    }

    pub(crate) fn number(&mut self, value: f32) -> &mut Self {
        self.whole(value.to_bits())
    }

    pub(crate) fn numbers(&mut self, values: impl IntoIterator<Item = f32>) -> &mut Self {
        self.wholes(values.into_iter().map(f32::to_bits))
    }

    /// Three numbers; whoever writes them adds a fourth word, which WGSL lets a member fill.
    pub(crate) fn vector(&mut self, value: Vec3) -> &mut Self {
        self.numbers(value.to_array())
    }

    pub(crate) fn four(&mut self, value: Vec4) -> &mut Self {
        self.numbers(value.to_array())
    }

    pub(crate) fn matrix(&mut self, value: Mat4) -> &mut Self {
        self.numbers(value.to_cols_array())
    }

    pub(crate) fn turn(&mut self, value: Mat3) -> &mut Self {
        for column in [value.x_axis, value.y_axis, value.z_axis] {
            self.vector(column).whole(0);
        }
        self
    }

    pub(crate) fn run(&self) -> &[u32] {
        &self.0
    }
}

/// How many words a run takes up in a buffer: each begins where a part of a buffer may be written.
pub(crate) fn placed(words: u64) -> u64 {
    words.next_multiple_of(2)
}
