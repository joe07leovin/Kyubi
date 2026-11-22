// The installed visualisers, as data: the catalogue beside their pages. Removing one from it
// removes its slot; nothing in the screen names a visualiser.
import { useQuery } from '@tanstack/react-query';
import { catalogue, type Manifest } from './contract';
import { queryKeys } from '../api/queryKeys';

export const CATALOGUE_URL = '/visualisers/catalog.json';

export function useCatalogue(): readonly Manifest[] {
  const { data } = useQuery({
    queryKey: queryKeys.visualisers,
    staleTime: Infinity,
    retry: false,
    queryFn: async ({ signal }) => {
      const answer = await fetch(CATALOGUE_URL, { signal, credentials: 'omit', cache: 'no-store' });
      return answer.ok ? catalogue(await answer.json()) : [];
    },
  });
  return data ?? [];
}
