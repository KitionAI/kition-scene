//! Response of a damped spring released at unit displacement with zero
//! velocity. Both driver curves and shape inertia use the same solution.

/// Displacement and the damped sine term used when integrating ramps.
/// The critical limit of sin(w t) / w is t.
pub(crate) fn response(decay: f64, wave: f64, age: f64) -> (f64, f64) {
    let envelope = (-decay * age).exp();
    let (sin, cos) = (wave * age).sin_cos();
    let sine = envelope * if wave == 0.0 { age } else { sin / wave };
    (envelope * cos + decay * sine, sine)
}

/// Ease into the loaded pose, then release it without a jump in velocity.
/// Period is the undamped period in the same coordinates as the sample.
pub(crate) fn pulse(time: f64, start: f64, peak: f64, period: f64, damping: f64) -> Result<f64, String> {
    if ![time, start, peak, period, damping].iter().all(|v| v.is_finite()) || !(peak - start).is_finite() || start >= peak {
        return Err("springPulse needs finite values and start < peak".into());
    }
    if period <= 0.0 || !(0.2..=1.0).contains(&damping) {
        return Err("springPulse needs a positive period and damping between 0.2 and 1".into());
    }
    if time <= start {
        return Ok(0.0);
    }
    if time <= peak {
        let u = (time - start) / (peak - start);
        return Ok(u * u * (3.0 - 2.0 * u));
    }
    // Use periods as the time base so even tiny positive periods are safe.
    let elapsed = time - peak;
    let age = if elapsed.is_finite() { elapsed / period } else { time / period - peak / period };
    let omega = std::f64::consts::TAU;
    let decay = damping * omega;
    if decay * age > 42.0 {
        return Ok(0.0);
    }
    Ok(response(decay, omega * (1.0 - damping * damping).sqrt(), age).0)
}
