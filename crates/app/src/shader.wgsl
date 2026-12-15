struct Camera {
    view_proj: mat4x4<f32>,
    eye: vec4<f32>,
    light: vec4<f32>,
    // x: 1 when the framebuffer expects gamma-encoded colour.
    params: vec4<f32>,
};
@group(0) @binding(0) var<uniform> camera: Camera;

struct Draw {
    transform: mat4x4<f32>,
    color: vec4<f32>,
};
@group(1) @binding(0) var<uniform> draw: Draw;

fn encode(c: vec3<f32>) -> vec3<f32> {
    if (camera.params.x > 0.5) {
        return pow(max(c, vec3<f32>(0.0)), vec3<f32>(1.0 / 2.2));
    }
    return c;
}

struct MeshOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) world: vec3<f32>,
};

@vertex
fn vs_mesh(@location(0) pos: vec3<f32>) -> MeshOut {
    var out: MeshOut;
    let world = draw.transform * vec4<f32>(pos, 1.0);
    out.clip = camera.view_proj * world;
    out.world = world.xyz;
    return out;
}

@fragment
fn fs_mesh(in: MeshOut, @builtin(front_facing) front: bool) -> @location(0) vec4<f32> {
    // Flat shading from screen-space derivatives, so no normals are uploaded.
    var n = normalize(cross(dpdx(in.world), dpdy(in.world)));
    let v = normalize(camera.eye.xyz - in.world);
    if (dot(n, v) < 0.0) {
        n = -n;
    }
    let l = camera.light.xyz;
    let diffuse = max(dot(n, l), 0.0);
    let spec = pow(max(dot(n, normalize(l + v)), 0.0), 40.0) * 0.2;
    // A visible back face means we are looking inside a part: a hole or a flipped triangle.
    var base = draw.color.rgb;
    if (!front) {
        base = vec3<f32>(0.75, 0.22, 0.2);
    }
    let c = base * (0.22 + 0.78 * diffuse) + vec3<f32>(spec);
    return vec4<f32>(encode(c), 1.0);
}

struct LineOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) color: vec4<f32>,
};

@vertex
fn vs_line(@location(0) pos: vec3<f32>, @location(1) color: vec4<f32>) -> LineOut {
    var out: LineOut;
    out.clip = camera.view_proj * draw.transform * vec4<f32>(pos, 1.0);
    out.color = color;
    return out;
}

@fragment
fn fs_line(in: LineOut) -> @location(0) vec4<f32> {
    return vec4<f32>(encode(in.color.rgb), in.color.a);
}
