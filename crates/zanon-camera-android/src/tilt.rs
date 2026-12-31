//! How the phone is held, from the accelerometer. The screen itself stays in portrait.

use std::ptr;

use ndk_sys::*;
use zanon_camera_core::capture::device_turn;

pub struct Tilt {
    manager: *mut ASensorManager,
    sensor: *const ASensor,
    queue: *mut ASensorEventQueue,
    turn: i32,
}

impl Tilt {
    /// Must be used on the thread that creates it. Without a sensor photos are saved as portrait.
    pub fn start() -> Tilt {
        let mut t = Tilt { manager: ptr::null_mut(), sensor: ptr::null(), queue: ptr::null_mut(), turn: 0 };
        unsafe {
            t.manager = ASensorManager_getInstanceForPackage(c"org.zanon.camera".as_ptr());
            if t.manager.is_null() {
                return t;
            }
            t.sensor = ASensorManager_getDefaultSensor(t.manager, ASENSOR_TYPE_ACCELEROMETER as i32);
            if t.sensor.is_null() {
                return t;
            }
            let looper = ALooper_prepare(ALOOPER_PREPARE_ALLOW_NON_CALLBACKS as i32);
            t.queue = ASensorManager_createEventQueue(t.manager, looper, 1, None, ptr::null_mut());
            if !t.queue.is_null() {
                ASensorEventQueue_enableSensor(t.queue, t.sensor);
                ASensorEventQueue_setEventRate(t.queue, t.sensor, 100_000);
            }
        }
        t
    }

    /// Clockwise turn from upright: 0, 90, 180 or 270 degrees.
    pub fn turn(&mut self) -> i32 {
        if self.queue.is_null() {
            return self.turn;
        }
        unsafe {
            let mut e: ASensorEvent = std::mem::zeroed();
            while ASensorEventQueue_getEvents(self.queue, &mut e, 1) > 0 {
                if e.type_ == ASENSOR_TYPE_ACCELEROMETER as i32 {
                    let v = e.__bindgen_anon_1.__bindgen_anon_1.data;
                    self.turn = device_turn(v[0], v[1], v[2], self.turn);
                }
            }
        }
        self.turn
    }
}

impl Drop for Tilt {
    fn drop(&mut self) {
        if !self.queue.is_null() {
            unsafe {
                ASensorEventQueue_disableSensor(self.queue, self.sensor);
                ASensorManager_destroyEventQueue(self.manager, self.queue);
            }
        }
    }
}
