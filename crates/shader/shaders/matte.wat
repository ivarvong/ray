;; The smallest material: a colour that goes everywhere evenly.
;; wat2wasm --enable-annotations matte.wat -o matte.wasm
(module
  (import "render" "in_z" (func $in_z (result f32)))
  (import "render" "curve" (func $curve (param i32 i32) (result f32)))
  (import "render" "value" (func $value (param i32 f32)))
  (func (export "eval") (local $k i32)
    (loop $next
      ;; colour / pi, times the cosine of the light coming in
      (call $value (local.get $k)
        (f32.mul (call $curve (i32.const 0) (local.get $k))
                 (f32.mul (call $in_z) (f32.const 0.31830987))))
      (br_if $next (i32.lt_u
        (local.tee $k (i32.add (local.get $k) (i32.const 1)))
        (i32.const 4)))))
  (@custom "render.params" "colour curve 0.5   share of light it sends back"))
