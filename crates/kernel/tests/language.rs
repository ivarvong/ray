use kernel::ir::*;
use kernel::{
    again, call, check, count, f, pick, program, select, turns, u, when, Array, Input, Interpreter,
    Output, Program, Tiny, F, U,
};

const IN: Input<U> = Input::new("a");
const OUT: Output<U> = Output::new("out");

fn run(p: &Program, input: Vec<u32>) -> Result<Vec<u32>, String> {
    let n = input.len();
    let mut b: Vec<Vec<u32>> =
        p.buffers.iter().map(|b| if b.output { vec![0; n] } else { input.clone() }).collect();
    Interpreter::new(p, Tiny::Keep)?.run(&mut b, n as u32)?;
    Ok(b.swap_remove(p.buffer("out").unwrap()))
}
fn each(g: impl FnOnce(U) -> U) -> Program {
    program("test", |i| OUT.set(i, g(IN.at(i))))
}

#[test]
fn loops_branches_and_calls_mean_what_rust_means() {
    // Collatz steps: a loop whose length depends on data, with a branch inside.
    let p = each(|n| {
        call(
            "steps",
            |n: U| {
                again((n, u(0)), |(n, k)| {
                    let go = n.gt(1);
                    let next = pick(go, || pick((n & 1).eq(0), || n >> 1, || n * 3 + 1), || n);
                    (go, (next, k + go.to_u()))
                })
                .1
            },
            n,
        )
    });
    let want = |mut n: u32| {
        let mut k = 0;
        while n > 1 {
            n = if n % 2 == 0 { n / 2 } else { 3 * n + 1 };
            k += 1;
        }
        k
    };
    let input: Vec<u32> = (1..2000).collect();
    assert_eq!(run(&p, input.clone()).unwrap(), input.into_iter().map(want).collect::<Vec<_>>());
}

#[test]
fn values_that_trade_places_in_a_loop_do() {
    let p = each(|n| count(n, (u(1), u(2)), |_, (a, b)| (b, a)).0);
    assert_eq!(run(&p, (0..8).collect()).unwrap(), [1, 2, 1, 2, 1, 2, 1, 2]);
}

#[test]
fn local_arrays_hold_what_was_put() {
    let p = each(|n| {
        let a = Array::<U>::new(8);
        count(u(8), (), |i, ()| a.set(i, i * i + n));
        count(u(8), u(0), |i, s| s + a.get(7 - i) * (i + 1))
    });
    let want = |n: u32| (0..8).map(|i: u32| ((7 - i).pow(2) + n) * (i + 1)).sum::<u32>();
    assert_eq!(run(&p, vec![0, 5]).unwrap(), [want(0), want(5)]);
}

#[test]
fn unspecified_results_are_errors() {
    let refuse = |p: Program, input: u32, why: &str| {
        let e = run(&p, vec![input]).unwrap_err();
        assert!(e.contains(why), "{e}");
    };
    refuse(each(|a| IN.at(a)), 7, "reads a[7], which has 1 words");
    refuse(each(|a| 1u32 / a), 0, "division by zero");
    refuse(each(|a| a << a), 32, "shift by 32");
    refuse(each(|a| a.to_f().bits()), (1 << 24) + 1, "may not fit a float");
    refuse(each(|a| a.float_bits().to_u()), (-1f32).to_bits(), "has no integer");
    refuse(
        each(|a| {
            let s = Array::<U>::new(2);
            s.set(0, a);
            s.get(1)
        }),
        0,
        "read before it is written",
    );
    refuse(
        each(|a| {
            let s = Array::<U>::new(2);
            s.set(a, a);
            a
        }),
        2,
        "2 slots",
    );
    let twice = program("test", |i| OUT.set(0, IN.at(i)));
    assert!(run(&twice, vec![1, 2]).unwrap_err().contains("written twice"));
}

#[test]
fn malformed_programs_are_refused() {
    let good = each(|a| pick(a.gt(3), || a + 1, || a * 2));
    assert!(check(&good).is_ok());
    let refuse = |change: &dyn Fn(&mut Program), why: &str| {
        let mut p = good.clone();
        change(&mut p);
        let e = check(&p).unwrap_err();
        assert!(e.contains(why), "{e}");
    };
    refuse(
        &|p| {
            p.funcs[0].body.stmts.remove(0);
        },
        "not defined",
    );
    refuse(
        &|p| {
            let s = p.funcs[0].body.stmts[0].clone();
            p.funcs[0].body.stmts.push(s);
        },
        "defined twice",
    );
    refuse(
        &|p| p.funcs[0].body.stmts.push(Stmt::Call { func: 0, args: vec![], out: vec![] }),
        "earlier functions",
    );
    refuse(
        &|p| p.funcs[0].body.stmts.push(Stmt::Store { buffer: 0, at: 0, value: 0 }),
        "cannot be written",
    );
    refuse(&|p| p.funcs[0].name = "a b".into(), "plain name");
    refuse(&|p| p.funcs[0].name = "out".into(), "two things");
    refuse(&|p| p.buffers.clear(), "no such buffer");
    refuse(
        &|p| {
            p.funcs[0].types.push(Ty::F32);
            let id = p.funcs[0].types.len() as u32 - 1;
            p.funcs[0].body.stmts.push(Stmt::Let(id, Op::Un(Un::Sqrt, 0)));
        },
        "U32 where F32 is needed",
    );
    // A value made inside one side of an if does not exist after it.
    refuse(
        &|p| {
            let inner = p.funcs[0]
                .body
                .stmts
                .iter()
                .find_map(|s| {
                    if let Stmt::If { then, .. } = s {
                        then.stmts.iter().find_map(|s| {
                            if let Stmt::Let(i, _) = s {
                                Some(*i)
                            } else {
                                None
                            }
                        })
                    } else {
                        None
                    }
                })
                .unwrap();
            p.funcs[0].body.stmts.push(Stmt::Store { buffer: 1, at: inner, value: inner });
        },
        "not defined",
    );
}

#[test]
fn a_product_used_once_is_fused_and_one_used_twice_is_not() {
    let fused = |p: &Program| {
        let mut n = 0;
        p.funcs[0].body.each(&mut |s| n += matches!(s, Stmt::Let(_, Op::Fma(..))) as u32);
        n
    };
    assert_eq!(
        fused(&each(|a| {
            let x = a.float_bits();
            (x * x + 1.0).bits()
        })),
        1
    );
    assert_eq!(
        fused(&each(|a| {
            let x = a.float_bits();
            (1.0 - x * x).bits()
        })),
        1
    );
    assert_eq!(
        fused(&each(|a| {
            let x = a.float_bits();
            let p = x * x;
            ((p + 1.0) / p).bits()
        })),
        0
    );
}

#[test]
fn nothing_is_left_that_nobody_reads() {
    let p = each(|a| {
        let _ = (a.float_bits() * 3.0).sqrt();
        pick(a.gt(1), || (a + 7, a), || (a, a)).1
    });
    let mut names = vec![];
    p.funcs[0].body.each(&mut |s| {
        if let Stmt::Let(_, op) = s {
            names.push(*op)
        }
    });
    assert!(!names.iter().any(|o| matches!(o, Op::Un(Un::Sqrt, _))), "{names:?}");
    // Effects stay.
    let p = program("test", |i| when(IN.at(i).gt(1), || OUT.set(i, u(9))));
    assert_eq!(run(&p, vec![0, 5]).unwrap(), [0, 9]);
}

/// Largest error in units of the last place over a spread of inputs.
fn ulps(g: fn(F) -> F, exact: impl Fn(f64) -> f64, inputs: Vec<f32>) -> f64 {
    let p = each(|a| g(a.float_bits()).bits());
    let got = run(&p, inputs.iter().map(|v| v.to_bits()).collect()).unwrap();
    inputs
        .iter()
        .zip(got)
        .map(|(&x, y)| {
            let want = exact(x as f64);
            // Near a zero of sine or logarithm the last place of 2^-24 is what counts.
            let unit = (want.abs().max(2f64.powi(-24)) as f32).next_up() as f64
                - (want.abs().max(2f64.powi(-24)) as f32) as f64;
            (f32::from_bits(y) as f64 - want).abs() / unit
        })
        .fold(0.0, f64::max)
}

#[test]
fn our_own_functions_are_within_apples_bound_for_its() {
    let spread = |lo: f64, hi: f64| {
        (0..200_000).map(|i| (lo + (hi - lo) * i as f64 / 199_999.0) as f32).collect::<Vec<_>>()
    };
    let tau = std::f64::consts::TAU;
    for (name, worst) in [
        ("sine", ulps(|x| kernel::math::sin_cos_turns(x).0, |x| (x * tau).sin(), spread(0.0, 1.0))),
        (
            "cosine",
            ulps(|x| kernel::math::sin_cos_turns(x).1, |x| (x * tau).cos(), spread(0.0, 1.0)),
        ),
        ("exp", ulps(kernel::math::exp, f64::exp, spread(-87.0, 88.7))),
        (
            "ln",
            ulps(
                kernel::math::ln,
                f64::ln,
                (0..200_000).map(|i| f32::from_bits(0x0080_0000 + i * 10_640)).collect(),
            ),
        ),
        (
            "direction",
            ulps(
                |x| kernel::math::turns_of(1.0 - x, x),
                |x| x.atan2((1.0 - x as f32) as f64) / tau,
                spread(0.01, 3.0),
            ),
        ),
    ] {
        println!("{name}: {worst:.2} units");
        assert!(worst <= 4.0, "{name}: {worst}");
    }
}

#[test]
fn select_takes_whole_records() {
    let p = each(|a| {
        let (x, y) = select(a.gt(2), (a, f(1.0)), (a + 1, f(2.0)));
        x + y.bits()
    });
    assert_eq!(run(&p, vec![1, 3]).unwrap(), [2 + 2f32.to_bits(), 3 + 1f32.to_bits()]);
}

/// Collatz steps, once as a loop and once as turns with a case for even and odd.
#[test]
fn wgsl_holds_few_variables_however_many_scopes() {
    // Apple's browsers allow a function 8,192 bytes of `var`s, all scopes added up.
    let bytes = |n: usize| {
        let p = program("many", |i| {
            let (_, v) = turns(
                (u(0), [i; 8].iter().fold(i, |a, &b| a + b)),
                &[
                    &|(x, v)| {
                        let mut v = v;
                        for k in 0..n as u32 {
                            v = pick(v.gt(k), || v + x, || pick(v.eq(k), || v * 3, || v));
                        }
                        (u(1), (x + 1, v))
                    },
                    &|(x, v)| (select(x.gt(9), u(2), u(0)), (x, v)),
                ],
            );
            OUT.set(i, v);
        });
        let s = kernel::wgsl::emit(&p, kernel::wgsl::Care::Fast);
        assert!(
            s.contains("switch (v") && s.contains("case 0u: {") && s.contains("default: {"),
            "{s}"
        );
        4 * s.matches(" var ").count()
    };
    assert_eq!(bytes(3), bytes(300));
    assert!(bytes(300) <= 40, "{}", bytes(300));
}

#[test]
fn turns_mean_a_loop_of_ifs() {
    let p = program("steps", |i| {
        let start = i + 1;
        let (_, n) = turns(
            (start, u(0)),
            &[
                &|(x, n)| (select(x.eq(1), u(3), select((x & 1).eq(0), u(1), u(2))), (x, n)),
                &|(x, n)| (u(0), (x >> 1, n + 1)),
                &|(x, n)| (u(0), (x * 3 + 1, n + 1)),
            ],
        );
        OUT.set(i, n);
    });
    let mut b = [vec![0; 300]];
    Interpreter::new(&p, Tiny::Keep).unwrap().run(&mut b, 300).unwrap();
    for (i, &n) in b[0].iter().enumerate() {
        let (mut x, mut k) = (i as u64 + 1, 0);
        while x != 1 {
            x = if x % 2 == 0 { x / 2 } else { 3 * x + 1 };
            k += 1;
        }
        assert_eq!(n, k, "from {}", i + 1);
    }
}
