use super::*;

const EXAMPLE: &str = include_str!("../../../examples/cat-pole/v8r90_carpet0.5_front.study.json");

fn example() -> Study {
    Study::from_json(EXAMPLE).unwrap()
}

#[test]
fn the_cat_pole_example_parses_and_round_trips() {
    let study = example();
    assert_eq!(study.parts.len(), 3);
    assert_eq!(study.supports.len(), 3);
    assert_eq!(study.part("COLLAR").unwrap().material.name, "PETG");
    assert_eq!(study.tolerance, 1e-3);
    assert_eq!(study.mesh.order, 2);
    let again = Study::from_json(&study.to_json().unwrap()).unwrap();
    assert_eq!(again, study);
}

#[test]
fn relative_step_paths_follow_the_study_file() {
    let mut study = example();
    study.resolve_paths(Path::new("/studies"));
    let Shape::Step { path } = &study.parts[1].geometry[0] else {
        panic!("not a STEP shape")
    };
    assert!(path.starts_with("/studies"));
}

#[test]
fn cuts_parse_resolve_and_round_trip() {
    let mut study = example();
    study.parts[2].cut = vec![
        Shape::Box {
            corner: [-175.5, -65.0, 600.0],
            size: [120.0, 215.0, 10.0],
        },
        Shape::Step {
            path: "notch.step".into(),
        },
    ];
    study.validate().unwrap();
    let back = Study::from_json(&study.to_json().unwrap()).unwrap();
    assert_eq!(back, study);
    study.resolve_paths(Path::new("/studies"));
    let Shape::Step { path } = &study.parts[2].cut[1] else {
        panic!("not a STEP shape")
    };
    assert!(path.starts_with("/studies"));
    // An empty cut list stays out of the JSON.
    assert!(!example().to_json().unwrap().contains("\"cut\""));
}

#[test]
fn broken_studies_say_what_is_wrong() {
    type Breaker = fn(&mut Study);
    let cases: Vec<(Breaker, &str)> = vec![
        (|s| s.parts.clear(), "no parts"),
        (|s| s.supports.clear(), "no supports"),
        (|s| s.parts[1].name = "board".into(), "two parts"),
        (
            |s| s.parts[0].name = "1st".into(),
            "must start with a letter",
        ),
        (|s| s.parts[0].material.poisson_ratio = 0.5, "Poisson"),
        (|s| s.parts[0].material.youngs_modulus = 0.0, "Young"),
        (|s| s.parts[0].geometry.clear(), "no geometry"),
        (
            |s| {
                s.parts[2].cut = vec![Shape::Box {
                    corner: [0.0; 3],
                    size: [1.0, 0.0, 1.0],
                }]
            },
            "box size",
        ),
        (|s| s.mesh.min_size = 10.0, "smallest mesh size"),
        (
            |s| s.parts[2].mesh_size = Some(9.0),
            "above the study's largest",
        ),
        (
            |s| s.supports[1].name = "cat".into(),
            "two supports or loads",
        ),
        (
            |s| {
                s.supports[2].kind = SupportKind::Displacement {
                    displacement: [None; 3],
                }
            },
            "every axis free",
        ),
        (
            |s| {
                s.loads[0] = Load::Force {
                    name: "cat".into(),
                    faces: vec![FaceSelector::Imprint {
                        name: "tail".into(),
                    }],
                    force: [0.0, 0.0, -1.0],
                }
            },
            "imprint `tail`",
        ),
        (
            |s| {
                s.loads[0] = Load::Force {
                    name: "cat".into(),
                    faces: vec![FaceSelector::InBox {
                        bounds: Bounds::default(),
                    }],
                    force: [0.0; 3],
                }
            },
            "no force",
        ),
        (
            |s| {
                s.parts[2].geometry[0] = Shape::Tube {
                    base: [0.0; 3],
                    axis: [0.0, 0.0, 1.0],
                    outer_radius: 5.0,
                    inner_radius: 6.0,
                }
            },
            "inner radius",
        ),
        (|s| s.outputs.peaks[0].part = "shelf".into(), "part `shelf`"),
    ];
    for (break_it, expected) in cases {
        let mut study = example();
        break_it(&mut study);
        let err = study.validate().unwrap_err().to_string();
        assert!(
            err.contains(expected),
            "`{err}` should mention `{expected}`"
        );
    }
}

#[test]
fn unsupported_things_say_so() {
    let mut study = example();
    study.mesh.order = 3;
    assert!(
        study
            .validate()
            .unwrap_err()
            .to_string()
            .starts_with("not supported yet")
    );
    let mut study = example();
    study.supports[0].target = Target::Faces(vec![FaceSelector::Solidcraft {
        reference: "face:12".into(),
    }]);
    assert!(matches!(study.validate(), Err(StudyError::Unsupported(_))));
    let mut study = example();
    study.hotspot_study = 2;
    assert!(matches!(study.validate(), Err(StudyError::Unsupported(_))));
    assert!(matches!(
        Study::from_json("{\"hotspot_study\": 1}"),
        Err(StudyError::Parse(_))
    ));
    assert!(matches!(
        Study::from_json(
            &EXAMPLE
                .replace("\"tolerance\"", "\"x\"")
                .replace("\"units\"", "\"unitz\"")
        ),
        Err(StudyError::Parse(_))
    ));
}

fn square(z: f64, side: f64) -> Vec<[f64; 3]> {
    vec![
        [0.0, 0.0, z],
        [side, 0.0, z],
        [side, side, z],
        [0.0, side, z],
    ]
}

#[test]
fn plane_selectors_check_coordinate_area_and_region() {
    let study = example();
    let pts = square(610.0, 10.0);
    let face = FaceSample {
        points: &pts,
        area: 100.0,
    };
    let plane = |area: Option<f64>, within: Option<Bounds>| FaceSelector::Plane {
        axis: Axis::Z,
        at: 610.0,
        area,
        area_tolerance: None,
        within,
    };
    assert!(study.face_matches(&plane(None, None), &face).unwrap());
    assert!(
        study
            .face_matches(&plane(Some(100.5), None), &face)
            .unwrap()
    );
    assert!(
        !study
            .face_matches(&plane(Some(144.0), None), &face)
            .unwrap()
    );
    let far = Bounds::new([50.0; 3], [60.0, 60.0, 700.0]);
    assert!(!study.face_matches(&plane(None, Some(far)), &face).unwrap());
    let off = FaceSelector::Plane {
        axis: Axis::Z,
        at: 600.0,
        area: None,
        area_tolerance: None,
        within: None,
    };
    assert!(!study.face_matches(&off, &face).unwrap());
    let empty = FaceSample {
        points: &[],
        area: 0.0,
    };
    assert!(!study.face_matches(&plane(None, None), &empty).unwrap());
}

#[test]
fn box_and_cylinder_selectors() {
    let study = example();
    let pts = square(5.0, 10.0);
    let face = FaceSample {
        points: &pts,
        area: 100.0,
    };
    let open_top = FaceSelector::InBox {
        bounds: Bounds {
            min: [Some(0.0), Some(0.0), None],
            max: [Some(10.0), Some(10.0), Some(5.0)],
        },
    };
    assert!(study.face_matches(&open_top, &face).unwrap());
    let tight = FaceSelector::InBox {
        bounds: Bounds::new([0.0; 3], [9.0, 10.0, 10.0]),
    };
    assert!(!study.face_matches(&tight, &face).unwrap());

    let ring: Vec<[f64; 3]> = (0..12)
        .map(|k| {
            let a = f64::from(k) * 0.5;
            [50.0 * a.cos(), 50.0 * a.sin(), 500.0 + f64::from(k)]
        })
        .collect();
    let bore = FaceSample {
        points: &ring,
        area: 1.0,
    };
    let cyl = |r: f64| FaceSelector::Cylinder {
        origin: [0.0, 0.0, 0.0],
        axis: [0.0, 0.0, 2.0],
        radius: r,
        within: None,
    };
    assert!(study.face_matches(&cyl(50.0), &bore).unwrap());
    assert!(!study.face_matches(&cyl(55.0), &bore).unwrap());
    assert!(!study.face_matches(&cyl(50.0), &face).unwrap());
}

#[test]
fn imprint_selectors_find_the_imprinted_patch() {
    let study = example();
    // The 12 mm screw patch at x = -150, y = 165, z = 690.
    let pts = vec![
        [-156.0, 165.0, 684.0],
        [-144.0, 165.0, 684.0],
        [-144.0, 165.0, 696.0],
        [-156.0, 165.0, 696.0],
    ];
    let patch = FaceSample {
        points: &pts,
        area: 144.0,
    };
    let left = FaceSelector::Imprint {
        name: "screw_left".into(),
    };
    let right = FaceSelector::Imprint {
        name: "screw_right".into(),
    };
    assert!(study.face_matches(&left, &patch).unwrap());
    assert!(!study.face_matches(&right, &patch).unwrap());
    // The rest of the wall face, with the patch cut out, is not the patch.
    let wall = FaceSample {
        points: &pts,
        area: 18000.0 - 288.0,
    };
    assert!(!study.face_matches(&left, &wall).unwrap());
    let unknown = FaceSelector::Imprint { name: "x".into() };
    assert!(study.face_matches(&unknown, &patch).is_err());
    let sc = FaceSelector::Solidcraft {
        reference: "f".into(),
    };
    assert!(matches!(
        study.face_matches(&sc, &patch),
        Err(SelectError::Unsupported(_))
    ));
}

#[test]
fn edge_selectors_check_box_and_length() {
    let study = example();
    let pts = vec![
        [-180.0, 165.0, 570.0],
        [-120.0, 165.0, 570.0],
        [-60.0, 165.0, 570.0],
    ];
    let edge = EdgeSample {
        points: &pts,
        length: 120.0,
    };
    let Target::Edges(selectors) = &study.supports[2].target else {
        panic!("edges expected")
    };
    assert!(study.edge_matches(&selectors[0], &edge).unwrap());
    let short = EdgeSample {
        points: &pts,
        length: 60.0,
    };
    assert!(!study.edge_matches(&selectors[0], &short).unwrap());
    let sc = EdgeSelector::Solidcraft {
        reference: "e".into(),
    };
    assert!(study.edge_matches(&sc, &edge).is_err());
}

#[test]
fn regions_and_peaks_filter_nodes() {
    let study = example();
    let away = &study.outputs.peaks[0];
    assert!(!away.admits([10.0, 10.0, 550.0]));
    assert!(away.admits([60.0, 0.0, 550.0]));
    let clean = &study.outputs.peaks[2];
    assert!(clean.admits([60.0, 0.0, 550.0]));
    assert!(!clean.admits([60.0, 0.0, 600.0]));
}

#[test]
fn imprint_corners_follow_the_cyclic_axes() {
    let imprint = Imprint::Rectangle {
        name: "p".into(),
        centre: [0.0, 10.0, 0.0],
        normal: Axis::Y,
        size: [2.0, 4.0],
    };
    // For a Y normal the size runs along Z then X.
    assert_eq!(imprint.corners()[0], [-2.0, 10.0, -1.0]);
    assert_eq!(imprint.corners()[2], [2.0, 10.0, 1.0]);
    assert_eq!(Axis::Z.others(), [Axis::X, Axis::Y]);
    assert_eq!(Axis::X.others(), [Axis::Y, Axis::Z]);
}

fn contact(a: &str, b: &str) -> Contact {
    Contact {
        name: "rest".into(),
        parts: [a.into(), b.into()],
        friction: 0.3,
        stiffness: None,
    }
}

#[test]
fn contacts_parse_and_check() {
    let mut study = example();
    study.contacts = vec![contact("collar", "board")];
    study.validate().unwrap();
    let again = Study::from_json(&study.to_json().unwrap()).unwrap();
    assert_eq!(again.contacts, study.contacts);

    let json = r#"{"name": "c", "parts": ["board", "collar"]}"#;
    let c: Contact = serde_json::from_str(json).unwrap();
    assert_eq!(c.friction, 0.0);
    assert_eq!(c.stiffness, None);

    type Breaker = fn(&mut Study);
    let cases: Vec<(Breaker, &str)> = vec![
        (
            |s| s.contacts = vec![contact("collar", "shelf")],
            "part `shelf`",
        ),
        (|s| s.contacts = vec![contact("collar", "COLLAR")], "twice"),
        (
            |s| s.contacts = vec![contact("collar", "board"), contact("board", "collar")],
            "two contacts",
        ),
        (
            |s| {
                let mut b = contact("board", "collar");
                b.name = "other".into();
                s.contacts = vec![contact("collar", "board"), b];
            },
            "in two contacts",
        ),
        (
            |s| {
                let mut c = contact("collar", "board");
                c.friction = -0.1;
                s.contacts = vec![c];
            },
            "friction",
        ),
        (
            |s| {
                let mut c = contact("collar", "board");
                c.stiffness = Some(0.0);
                s.contacts = vec![c];
            },
            "stiffness",
        ),
        (
            |s| {
                let mut c = contact("collar", "board");
                c.name = "2x".into();
                s.contacts = vec![c];
            },
            "must start with a letter",
        ),
    ];
    for (i, (breaker, expected)) in cases.into_iter().enumerate() {
        let mut s = example();
        breaker(&mut s);
        let e = s.validate().unwrap_err().to_string();
        assert!(e.contains(expected), "case {i}: `{e}` lacks `{expected}`");
    }
}
