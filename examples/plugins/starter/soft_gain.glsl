precision mediump float;
uniform sampler2D tDiffuse;
uniform float Gain;
uniform float Time;
varying vec2 vUvScaled;

void main() {
    vec4 color = texture2D(tDiffuse, vUvScaled);
    gl_FragColor = vec4(color.rgb * clamp(Gain, 0.0, 4.0), color.a);
}
