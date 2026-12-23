import test from 'node:test';
import assert from 'node:assert/strict';
import { webShader } from './wgsl.js';

test('Dawn samples Bevy PBR bindings directly and keeps each material slot separate', () => {
  const sample = name => `{
    let texture = _1bevy_pbr_render__1pbr_bindings__2${name}_texture;
    let sampler_ = _1bevy_pbr_render__1pbr_bindings__2${name}_sampler;
    let coords = uv;
    c *= textureSampleBias(texture, sampler_, coords, bias.mip_bias);
  }`;
  const shader = { label:'pbr', code:sample('base_color') + sample('occlusion') };
  const fixed = webShader(shader);
  assert.equal(fixed.label, shader.label);
  assert.doesNotMatch(fixed.code, /let (?:texture|sampler_)/);
  assert.match(fixed.code, /base_color_texture, \w+base_color_sampler, coords/);
  assert.match(fixed.code, /occlusion_texture, \w+occlusion_sampler, coords/);
  assert.equal(webShader(fixed), fixed);
  const own = { code:'let texture = 3.0;' };
  assert.equal(webShader(own), own);
});
