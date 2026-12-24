#version 300 es
// Blue is mixed with green. The simulation is the one of Machado, Oliveira and Fernandes (2009)
precision highp float;

in vec2 v_texcoord;
uniform sampler2D tex;
out vec4 fragColor;

const mat3 seen = mat3(
    1.255528, -0.078411, 0.004733,
    -0.076749, 0.930809, 0.691367,
    -0.178779, 0.147602, 0.303900);
const mat3 shift = mat3(
    1.0, 0.0, 0.0,
    0.0, 1.0, 0.0,
    0.7, 0.7, 0.0);

void main() {
    vec4 pixel = texture(tex, v_texcoord);
    vec3 light = pow(pixel.rgb, vec3(2.2));
    // What that eye does not tell apart goes to the colors that it does
    vec3 lost = light - seen * light;
    light += shift * lost;
    fragColor = vec4(pow(clamp(light, 0.0, 1.0), vec3(1.0 / 2.2)), pixel.a);
}
