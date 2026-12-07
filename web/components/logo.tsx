import type { CSSProperties } from "react";

/**
 * Tamtry brand marks. Geometry is hand-reconstructed vector paths, filled with
 * currentColor so the marks follow the surrounding text color.
 */

const T_SOLID =
  "M50 0L581 0L631 50L631 137L581 187L437 187L437 810L379 868L296 868L238 810L238 187L50 187L0 137L0 50Z";

const T_TILES: readonly string[] = [
  "M675.2 0.5L718.2 43.5L675.2 86.5L632.2 43.5Z",
  "M768.9 0.5L811.9 43.5L768.9 86.5L725.9 43.5Z",
  "M862.7 0.5L905.7 43.5L862.7 86.5L819.7 43.5Z",
  "M956.4 0.5L999.4 43.5L956.4 86.5L913.4 43.5Z",
  "M1050.1 0.5L1093.1 43.5L1050.1 86.5L1007.1 43.5Z",
  "M1143.9 0.5L1186.9 43.5L1143.9 86.5L1100.9 43.5Z",
  "M1237.6 0.5L1280.6 43.5L1237.6 86.5L1194.6 43.5Z",
  "M675.2 94.2L718.2 137.2L675.2 180.2L632.2 137.2Z",
  "M768.9 94.2L811.9 137.2L768.9 180.2L725.9 137.2Z",
  "M862.7 94.2L905.7 137.2L862.7 180.2L819.7 137.2Z",
  "M956.4 94.2L999.4 137.2L956.4 180.2L913.4 137.2Z",
  "M1050.1 94.2L1093.1 137.2L1050.1 180.2L1007.1 137.2Z",
  "M1143.9 94.2L1186.9 137.2L1143.9 180.2L1100.9 137.2Z",
  "M1237.6 94.2L1280.6 137.2L1237.6 180.2L1194.6 137.2Z",
  "M909.5 188L952.5 231L909.5 274L866.5 231Z",
  "M1003.3 188L1046.3 231L1003.3 274L960.3 231Z",
  "M909.5 281.7L952.5 324.7L909.5 367.7L866.5 324.7Z",
  "M1003.3 281.7L1046.3 324.7L1003.3 367.7L960.3 324.7Z",
  "M909.5 375.4L952.5 418.4L909.5 461.4L866.5 418.4Z",
  "M1003.3 375.4L1046.3 418.4L1003.3 461.4L960.3 418.4Z",
  "M909.5 469.2L952.5 512.2L909.5 555.2L866.5 512.2Z",
  "M1003.3 469.2L1046.3 512.2L1003.3 555.2L960.3 512.2Z",
  "M909.5 562.9L952.5 605.9L909.5 648.9L866.5 605.9Z",
  "M1003.3 562.9L1046.3 605.9L1003.3 648.9L960.3 605.9Z",
  "M909.5 656.6L952.5 699.6L909.5 742.6L866.5 699.6Z",
  "M1003.3 656.6L1046.3 699.6L1003.3 742.6L960.3 699.6Z",
  "M909.5 750.3L952.5 793.3L909.5 836.3L866.5 793.3Z",
  "M1003.3 750.3L1046.3 793.3L1003.3 836.3L960.3 793.3Z"
];

const LATTICE =
  "M250.3 564.7A7 7 0 0 1 260.2 564.7L456.8 761.3A7 7 0 0 1 456.8 771.2L312.9 915.1L362.4 964.6L506.3 820.7A7 7 0 0 1 516.1 820.7L660 964.6L709.5 915.1L565.6 771.2A7 7 0 0 1 565.6 761.3L762.2 564.7A7 7 0 0 1 772.1 564.7L916 708.6L965.5 659.1L821.6 515.2A7 7 0 0 1 821.6 505.4L965.5 361.5L916 312L772.1 455.9A7 7 0 0 1 762.2 455.9L565.6 259.3A7 7 0 0 1 565.6 249.4L709.5 105.5L660 56L516.1 199.9A7 7 0 0 1 506.3 199.9L362.4 56L312.9 105.5L456.8 249.4A7 7 0 0 1 456.8 259.3L260.2 455.9A7 7 0 0 1 250.3 455.9L106.4 312L56.9 361.5L200.8 505.4A7 7 0 0 1 200.8 515.2L56.9 659.1L106.4 708.6ZM506.3 308.8A7 7 0 0 1 516.1 308.8L712.7 505.4A7 7 0 0 1 712.7 515.2L516.1 711.8A7 7 0 0 1 506.3 711.8L309.7 515.2A7 7 0 0 1 309.7 505.4ZM56.5 155.3L101.1 199.9L195.5 105.5L150.9 60.9ZM866.2 55.6L821.6 100.2L916 194.6L960.6 150ZM965.9 865.3L921.3 820.7L826.9 915.1L871.5 959.7ZM156.2 965L200.8 920.4L106.4 826L61.8 870.6ZM211.9 103L257.3 148.5L302.8 103L257.3 57.5ZM58.4 256.4L103.9 301.9L149.4 256.4L103.9 211ZM719.6 103L765.1 148.5L810.5 103L765.1 57.5ZM873 256.4L918.5 301.9L964 256.4L918.5 211ZM58.4 764.2L103.9 809.6L149.4 764.2L103.9 718.7ZM211.9 917.6L257.3 963.1L302.8 917.6L257.3 872.1ZM873 764.2L918.5 809.6L964 764.2L918.5 718.7ZM719.6 917.6L765.1 963.1L810.5 917.6L765.1 872.1Z";

/** The T wordmark: a solid chamfered T beside a T built from diamond tiles. */
export function TMark({ height = 28, className }: { height?: number; className?: string }) {
  const width = (height * 1281) / 868;
  return (
    <svg
      className={className ? `tmark ${className}` : "tmark"}
      width={width}
      height={height}
      viewBox="0 0 1281 868"
      fill="currentColor"
      aria-hidden="true"
      focusable="false"
    >
      <path d={T_SOLID} />
      {T_TILES.map((d, i) => (
        <path key={i} className="tile" d={d} style={{ "--i": i } as CSSProperties} />
      ))}
    </svg>
  );
}

/** The lattice mark: a diamond lattice of chamfered bars with tiles at the edges. */
export function LatticeMark({ size = 32, className }: { size?: number; className?: string }) {
  return (
    <svg
      className={className ? `lattice ${className}` : "lattice"}
      width={size}
      height={size}
      viewBox="21 20 980 980"
      fill="currentColor"
      fillRule="evenodd"
      aria-hidden="true"
      focusable="false"
    >
      <path d={LATTICE} />
    </svg>
  );
}

/**
 * The Grok logomark, used only to credit Grok in the attribution line.
 * Geometry is the unmodified official artwork (Grok_Logomark_Dark.svg from
 * https://data.x.ai/logos/SpaceXAI_Grok_Assets.zip, linked on https://x.ai/brand);
 * only the fill is set to currentColor. Grok is a trademark of SpaceX Super
 * Intelligence LLC. Its use here does not imply endorsement.
 */
export function GrokMark({ className }: { className?: string }) {
  return (
    <svg
      className={className ? `grok-mark ${className}` : "grok-mark"}
      viewBox="0 0 1024 1024"
      fill="currentColor"
      role="img"
      aria-label="Grok"
    >
      <title>Grok</title>
      <path d="M395.479 633.828L735.91 381.105C752.599 368.715 776.454 373.548 784.406 392.792C826.26 494.285 807.561 616.253 724.288 699.996C641.016 783.739 525.151 802.104 419.247 760.277L303.556 814.143C469.49 928.202 670.987 899.995 796.901 773.282C896.776 672.843 927.708 535.937 898.785 412.476L899.047 412.739C857.105 231.37 909.358 158.874 1016.4 10.6326C1018.93 7.11771 1021.47 3.60279 1024 0L883.144 141.651V141.212L395.392 633.916" />
      <path d="M325.226 695.251C206.128 580.84 226.662 403.776 328.285 301.668C403.431 226.097 526.549 195.254 634.026 240.596L749.454 186.994C728.657 171.88 702.007 155.623 671.424 144.2C533.19 86.9942 367.693 115.465 255.323 228.382C147.234 337.081 113.244 504.215 171.613 646.833C215.216 753.423 143.739 828.818 71.7385 904.916C46.2237 931.893 20.6216 958.87 0 987.429L325.139 695.339" />
    </svg>
  );
}
