// SPDX-License-Identifier: Apache-2.0

//! MPU (Memory Protection Unit) manager trait.
//!
//! Legacy hooks, not the active isolated-task contract. The kernel does not
//! call these hooks at boot or on context switches; the existing Xtensa
//! implementation is a no-op. See `crate::isolation` for validated task grants.

use crate::types::*;

// The opt-in isolated-task path uses `crate::isolation` and a fallible geometry
// contract. These legacy infallible hooks do not establish an isolation domain.

/// Manages the hardware MPU regions for task isolation.
pub trait MpuManager {
    /// Configure one MPU region at the given index.
    ///
    /// ```no_run
    /// use hal::mpu::*;
    /// fn example<T: MpuManager>(region: &hal::types::RegionDescriptor) {
    ///     T::configure_region(0, region);
    /// }
    /// ```
    fn configure_region(index: u8, desc: &RegionDescriptor);

    /// Activate the set of regions belonging to a task.
    ///
    /// ```no_run
    /// use hal::mpu::*;
    /// fn example<T: MpuManager>(task: &TaskDescriptor) {
    ///     T::activate_task_regions(task);
    /// }
    /// ```
    fn activate_task_regions(task: &TaskDescriptor);

    /// Clear all user-mode regions (enter kernel mode).
    ///
    /// ```no_run
    /// use hal::mpu::*;
    /// fn example<T: MpuManager>() {
    ///     T::clear_user_regions();
    /// }
    /// ```
    fn clear_user_regions();
}

/// Scheduler-facing task descriptor read by the MPU manager.
pub struct TaskDescriptor {
    pub id: TaskId,
    pub stack_base: u32,
    pub stack_size: u32,
    pub data_regions: &'static [RegionDescriptor],
}
