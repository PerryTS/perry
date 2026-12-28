use super::*;

#[test]
fn c_task_cancel_is_idempotent_and_blocks_all_further_task_execution() {
    crate::gc::gc_init();
    unsafe extern "C" fn count(data: *mut c_void) {
        *data.cast::<u32>() += 1;
    }
    unsafe {
        for operation in 0..4 {
            let task = perry_component_frame_task_new();
            assert_eq!(perry_component_frame_task_cancel(task), 0);
            assert_eq!(perry_component_frame_task_cancel(task), 0);
            assert_eq!(perry_component_frame_failed(task), 0);
            let mut calls = 0u32;
            match operation {
                0 => assert_eq!(perry_component_frame_task_ready(task), -1),
                1 => assert_eq!(perry_component_frame_task_checkpoint(task), -1),
                2 => assert_eq!(
                    perry_component_frame_task_resume(task, Some(count), (&raw mut calls).cast()),
                    -1
                ),
                _ => assert_eq!(perry_component_frame_task_call(task, 0, 0, 0), 0),
            }
            assert_eq!(calls, 0);
            assert_eq!(perry_component_frame_failed(task), 1);
            assert!(job_domain::current().is_none());
            perry_component_frame_drop(task);
        }
        let ordinary = perry_component_frame_new();
        assert_eq!(perry_component_frame_task_cancel(ordinary), -1);
        assert_eq!(perry_component_frame_failed(ordinary), 1);
        perry_component_frame_drop(ordinary);
    }
}
