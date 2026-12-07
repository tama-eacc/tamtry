const WIDTHS = [480, 720, 864] as const;

type Crop = "full" | "emblem" | "neck";

function set(ext: string): string {
  return WIDTHS.map((width) => `/art/tamtry-cyborg-${width}.${ext} ${width}w`).join(", ");
}

export function Portrait({
  id,
  crop = "full",
  alt = "White-haired cyborg in headphones, drawn in halftone ink, with a magenta emblem in the ear cup.",
  sizes = "(max-width: 980px) 92vw, 42vw",
}: {
  id?: string;
  crop?: Crop;
  alt?: string;
  sizes?: string;
}) {
  const decorative = alt === "";
  return (
    <picture id={id} className={`portrait portrait-${crop}`}>
      <source type="image/avif" srcSet={set("avif")} sizes={sizes} />
      <source type="image/webp" srcSet={set("webp")} sizes={sizes} />
      <img
        src="/art/tamtry-cyborg-864.jpg"
        srcSet={set("jpg")}
        sizes={sizes}
        width={864}
        height={1152}
        alt={alt}
        decoding="async"
        loading={crop === "full" ? "eager" : "lazy"}
        fetchPriority={crop === "full" ? "high" : "auto"}
        aria-hidden={decorative ? true : undefined}
      />
    </picture>
  );
}

export function ArtFrame({ id }: { id?: string }) {
  return (
    <div className="torn">
      <Portrait id={id} />
      <span className="glitch-layer glitch-cyan" aria-hidden="true" />
      <span className="glitch-layer glitch-magenta" aria-hidden="true" />
    </div>
  );
}

export function Shards() {
  return (
    <>
      <i className="shard shard-a" />
      <i className="shard shard-b" />
      <i className="shard shard-c" />
    </>
  );
}

export function Bolt() {
  return (
    <svg className="chart" viewBox="0 0 640 80" aria-hidden="true">
      <path d="M0 40 H80 L120 18 L170 58 L230 22 L300 48 L360 30 L430 52 L500 16 L560 40 H640" />
    </svg>
  );
}
