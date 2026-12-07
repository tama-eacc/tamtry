import { CoinPage } from "@/components/coin-page";

export const dynamicParams = false;

export function generateStaticParams() {
  return [{ slug: [] as string[] }];
}

export default function Page() {
  return <CoinPage />;
}
