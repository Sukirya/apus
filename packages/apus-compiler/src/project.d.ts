declare namespace JSX {
  type Element = number;
  interface ElementChildrenAttribute { children: {}; }
  interface IntrinsicElements {}
}

declare module "*.svg" {
  const src: string;
  export default src;
}

declare module "*.png" {
  const src: string;
  export default src;
}
