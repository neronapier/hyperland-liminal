#version 300 es
// Only how bright each thing is
precision highp float;

in vec2 v_texcoord;
uniform sampler2D tex;
out vec4 fragColor;

void main() {
    vec4 pixel = texture(tex, v_texcoord);
    vec3 light = pow(pixel.rgb, vec3(2.2));
    light = vec3(dot(light, vec3(0.2126, 0.7152, 0.0722)));
    fragColor = vec4(pow(clamp(light, 0.0, 1.0), vec3(1.0 / 2.2)), pixel.a);
}
