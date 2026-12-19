import Link from "next/link";

export default function NotFound() {
  return (
    <div className="page prose">
      <p className="kicker">404</p>
      <h1>That page is not on the board.</h1>
      <Link className="primary" href="/">Home</Link>
    </div>
  );
}
