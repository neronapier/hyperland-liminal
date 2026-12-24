#version 300 es
// Green is mixed with red. The simulation is the one of Machado, Oliveira and Fernandes (2009)
precision highp float;

in vec2 v_texcoord;
uniform sampler2D tex;
out vec4 fragColor;

const mat3 seen = mat3(
    0.367322, 0.280085, -0.011820,
    0.860646, 0.672501, 0.042940,
    -0.227968, 0.047413, 0.968881);
const mat3 shift = mat3(
    1.0, 0.0, 0.0,
    0.7, 0.0, 0.7,
    0.0, 0.0, 1.0);

void main() {
    vec4 pixel = texture(tex, v_texcoord);
    vec3 light = pow(pixel.rgb, vec3(2.2));
    // What that eye does not tell apart goes to the colors that it does
    vec3 lost = light - seen * light;
    light += shift * lost;
    fragColor = vec4(pow(clamp(light, 0.0, 1.0), vec3(1.0 / 2.2)), pixel.a);
}
