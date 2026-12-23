// Bevy's generated material shader aliases texture and sampler handles with let.
// Dawn rejects those aliases. Inline the matching global bindings at their one
// sample site. Confine the rewrite to one generated block and leave other WGSL alone.
export function webShader(descriptor) {
  const { code } = descriptor;
  if (!code.includes('pbr_bindings__') || !code.includes('let texture =')) return descriptor;
  const pair = /let texture = (\w+pbr_bindings__\w+_texture);\s*let sampler_ = (\w+pbr_bindings__\w+_sampler);([^{}]*?\btextureSample\w*\()texture, sampler_,/g;
  return { ...descriptor, code: code.replace(pair, '$3$1, $2,') };
}
