// `svelte/internal/client` is exported by the Svelte package but ships no type
// declarations for it. The harness imports `proxy` to build the reactive props
// object it mounts a component with, so the one function it uses is declared here
// instead of leaving the import implicitly `any`.
declare module "svelte/internal/client" {
  export function proxy<T extends object>(value: T): T;
}