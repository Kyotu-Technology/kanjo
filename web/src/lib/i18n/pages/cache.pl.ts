import { plural } from '../core';
import type en from './cache.en';

const pl: typeof en = {
  title: 'Pamięć podręczna',
  lede: 'Czy pamięć podręczna promptu wygasa między zapytaniami, ile kosztuje jej ponowny zapis i czy pomogłoby podtrzymanie.',
  verdict: {
    no_data: 'Brak zapytań korzystających z pamięci podręcznej w ostatnich {days} dniach.',
    none: 'W ostatnich {days} dniach pamięć podręczna promptu ani razu nie wygasła, zanim Claude Code do niej wrócił.',
    expired: plural({
      one: 'W ostatnich {days} dniach pamięć podręczna promptu wygasła raz i około {tokens} tokenów zapisano ponownie (około {cost}, szacunek).',
      few: 'W ostatnich {days} dniach pamięć podręczna promptu wygasła {count} razy i około {tokens} tokenów zapisano ponownie (około {cost}, szacunek).',
      many: 'W ostatnich {days} dniach pamięć podręczna promptu wygasła {count} razy i około {tokens} tokenów zapisano ponownie (około {cost}, szacunek).',
      other: 'W ostatnich {days} dniach pamięć podręczna promptu wygasła {count} razy i około {tokens} tokenów zapisano ponownie (około {cost}, szacunek).',
    }),
    expired_unpriced: plural({
      one: 'W ostatnich {days} dniach pamięć podręczna promptu wygasła raz i około {tokens} tokenów zapisano ponownie.',
      few: 'W ostatnich {days} dniach pamięć podręczna promptu wygasła {count} razy i około {tokens} tokenów zapisano ponownie.',
      many: 'W ostatnich {days} dniach pamięć podręczna promptu wygasła {count} razy i około {tokens} tokenów zapisano ponownie.',
      other: 'W ostatnich {days} dniach pamięć podręczna promptu wygasła {count} razy i około {tokens} tokenów zapisano ponownie.',
    }),
    idle_only: 'Podtrzymanie nie zapobiegłoby żadnemu z nich: każde nastąpiło po ponad 12 godzinach bezczynności albo w sesji, której pamięć podręczna żyje tylko 5 minut.',
    preventable: plural({
      one: 'Jednego z nich można było uniknąć dzięki podtrzymaniu.',
      few: '{count} z nich można było uniknąć dzięki podtrzymaniu.',
      many: '{count} z nich można było uniknąć dzięki podtrzymaniu.',
      other: '{count} z nich można było uniknąć dzięki podtrzymaniu.',
    }),
    switch_on: plural({
      one: 'Jednego z nich można było uniknąć: podtrzymanie dla {parts} jest wyłączone.',
      few: '{count} z nich można było uniknąć: podtrzymanie dla {parts} jest wyłączone.',
      many: '{count} z nich można było uniknąć: podtrzymanie dla {parts} jest wyłączone.',
      other: '{count} z nich można było uniknąć: podtrzymanie dla {parts} jest wyłączone.',
    }),
    already_on: plural({
      one: 'Jedno z nich jest rodzaju, któremu zapobiega podtrzymanie, a podtrzymanie jest już włączone; mogło nastąpić przed jego włączeniem albo podczas przerwy lub w sesji, której Twoje ustawienia nie obejmują.',
      few: '{count} z nich są rodzaju, któremu zapobiega podtrzymanie, a podtrzymanie jest już włączone; mogły nastąpić przed jego włączeniem albo podczas przerw lub w sesjach, których Twoje ustawienia nie obejmują.',
      many: '{count} z nich jest rodzaju, któremu zapobiega podtrzymanie, a podtrzymanie jest już włączone; mogły nastąpić przed jego włączeniem albo podczas przerw lub w sesjach, których Twoje ustawienia nie obejmują.',
      other: '{count} z nich jest rodzaju, któremu zapobiega podtrzymanie, a podtrzymanie jest już włączone; mogły nastąpić przed jego włączeniem albo podczas przerw lub w sesjach, których Twoje ustawienia nie obejmują.',
    }),
    action: 'Włącz podtrzymanie',
    and: '{a} i {b}',
  },
  part: {
    session: 'głównej sesji',
    agents: 'agentów workflow',
    keep_warm: 'bezczynnych sesji',
  },
  tiles: {
    title: 'Ponowne użycie pamięci podręcznej',
    today: 'Dziś',
    week: 'Ostatnie 7 dni',
    month: 'Ostatnie 30 dni',
  },
  daily: {
    title: 'Ponowne użycie i wygaśnięcia według dni',
    subtitle: 'Ostatnie 30 dni',
    ratio: 'Odczytane z pamięci podręcznej',
    expiries: 'Wygaśnięcia',
    tokens: 'Zapisane ponownie',
    peak: plural({
      one: 'Najwięcej wygaśnięć {date}: {count}.',
      few: 'Najwięcej wygaśnięć {date}: {count}.',
      many: 'Najwięcej wygaśnięć {date}: {count}.',
      other: 'Najwięcej wygaśnięć {date}: {count}.',
    }),
  },
  kinds: {
    title: 'Wygaśnięcia według rodzaju',
    subtitle: 'Ostatnie 30 dni, szacunek',
    count: 'Wygaśnięcia',
    sessions: plural({ one: 'w {count} sesji', few: 'w {count} sesjach', many: 'w {count} sesjach', other: 'w {count} sesjach' }),
    tokens: 'Zapisane ponownie',
    cost: 'Dodatkowy koszt',
    prevented_by: 'Zapobiega',
    nothing: 'Nic',
    preventable: 'Do uniknięcia: {n} z {count}',
    keepalive_part: 'Podtrzymanie dla {part}',
    kind: {
      main_waiting: 'Główna sesja czekająca na pracę w tle',
      agent: 'Subagenci i agenci workflow',
      main_idle: 'Główna sesja pozostawiona bez pracy',
    },
    about: {
      main_waiting: 'Subagent lub workflow działał dłużej, niż trwa pamięć podręczna, więc czekająca na niego rozmowa została zapisana do pamięci od nowa.',
      agent: 'Agent czekał dłużej niż jego 5-minutowa pamięć podręczna, na przykład na długie polecenie, i zapisał swój kontekst od nowa.',
      main_idle: 'Wróciłeś po przerwie dłuższej, niż trwa pamięć podręczna. Podtrzymanie bezczynnej sesji obejmuje przerwy do 12 godzin, gdy pamięć żyje godzinę.',
    },
  },
  recent: {
    title: 'Ostatnie wygaśnięcia',
    none: 'Brak wygaśnięć w ostatnich 30 dniach.',
    col_when: 'Kiedy',
    col_session: 'Sesja',
    col_kind: 'Rodzaj',
    col_agent: 'Typ agenta',
    col_gap: 'Przerwa',
    col_tokens: 'Zapisane ponownie',
    col_cost: 'Dodatkowy koszt',
    gap: '{gap} (pamięć {ttl})',
    min_sec: '{m} min {s} s',
    kind: {
      main_waiting: 'Czekanie na pracę w tle',
      agent: 'Agent',
      main_idle: 'Bezczynność',
    },
  },
  summary: {
    title: 'Pamięć podręczna promptu',
    ratio: '{pct} odczytane z pamięci podręcznej w ostatnich 30 dniach',
    none: 'Brak zapytań korzystających z pamięci podręcznej w ostatnich 30 dniach.',
    expiries: plural({ one: 'Pamięć podręczna wygasła raz.', few: 'Pamięć podręczna wygasła {count} razy.', many: 'Pamięć podręczna wygasła {count} razy.', other: 'Pamięć podręczna wygasła {count} razy.' }),
    no_expiries: 'Pamięć podręczna nie wygasła.',
    open: 'Otwórz stronę Pamięć podręczna',
  },
};

export default pl;
