# How fast heads and chunks are read

Measured on January 1 2027 at 6:40 AM PST, on an Intel Core i9-10910 in a Linux container (Docker on a Mac). The run held the lock
that the other lanes' builds and tests take, but the load average was still 2.3 to 2.4. The raw numbers show the spread.

- **ours, rustc** and **ours, Rattle** are this library, built by `cargo build --release` (rustc 1.96.1) and by Rattle's O3 (commit
  `3237c1496`). The Rattle program is built with `proved = False`, as its rule says, from the sources that `bazel build` proves.
- **hyper** (rustc): heads are read by httparse 1.10.1 and put into http 1.6.0's types in the way that hyper does, by code in
  `original/`. hyper 1.13.1's chunk decoder isn't public, so for chunks this is a whole exchange of its client in memory, with its tasks and
  channels. That is more work than ours, and no fair comparison of the decoders.
- **httparse** (rustc) alone finds where the parts are, and makes no types of them. For chunks it finds the sizes, and each chunk is copied.
- **Ironwire** is `crates/` of https://github.com/chtouroudev-ui/Ironwire, commit `74c76b2` (Apache-2.0), built by Rattle the same way. It only finds
  where the parts are, and for chunks copies nothing. It reads no responses.
- **PraxisGrove** is https://github.com/PraxisGrove/rattle-http, commit `9e9154a` (Apache-2.0), built by Rattle the same way. It copies names
  and values into strings, and chunks into one list. It isn't proved.
- **mikekelly** is https://github.com/mikekelly/rattle-http1, commit `4f92740` (MIT), built by Rattle the same way. Only its request parser was run.

Times are microseconds for a whole round, the median of 7 runs, each itself the median of 15 rounds. Lower is better. A round reads 10,000 heads
or 100 bodies: `small` is a request with 2 fields, `browser` one with 12, `response` has 9, `chunks-64` is 64 KiB in chunks of 64 bytes, and
`chunks-16k` is 1 MiB in chunks of 16 KiB.

| What | hyper | httparse | ours, rustc | ours, Rattle | Ironwire | PraxisGrove | mikekelly |
|---|---|---|---|---|---|---|---|
| small | 4655 | 1559 | 5916 | 5128 | 1134 | 3287 | 8891 |
| browser | 16727 | 3849 | 35246 | 21484 | 10131 | 13471 | 59832 |
| response | 9577 | 2645 | 17245 | 11540 |  | 8603 |  |
| chunks-64 | 56077 | 2347 | 7994 | 4221 | 724 | 2077 |  |
| chunks-16k | 110300 | 2761 | 8416 | 8710 | 108 | 6517 |  |

Where this library loses:

- Heads, to hyper: 1.1 to 1.3 times its time with Rattle and 1.3 to 2.1 times with rustc. hyper's values are parts of the buffer that came in, and
  ours are copies.
- Heads, to PraxisGrove: 1.3 to 1.6 times its time with Rattle. It looks up no names, parses no URI and keeps a plain list.
- Chunks, to PraxisGrove: 2.0 times its time for small ones and 1.3 times for large ones. It gives one list, and ours a shared piece for each chunk.
- Everything, to httparse and Ironwire, which do less: they say where the parts are.

It wins only against mikekelly's parser and, for chunks, against hyper's whole client.

```sh
RATTLE=/path/to/rattle/rattle OUT=/some/folder ./run.sh build
OUT=/some/folder ./run.sh measure
```

The other Rattle libraries need `EXTRA="iron praxis kelly"` and programs of their own in `OUT`, as `httpcore-iron` and so on.

## Raw numbers

Run, what, program, median and least nanoseconds of a round, and a sum of the lengths that were read, which is the same for all programs.

```text
1 small hyper-rustc 5647900 4483701 360000
1 small httparse-rustc 2250339 1821112 360000
1 small ours-rustc 5915639 5536646 360000
1 small ours-rattle 5755491 4073497 360000
1 small iron 1133820 1082604 360000
1 small praxis 2730047 2662054 360000
1 small kelly 8890641 8580433 360000
1 browser hyper-rustc 15088309 14305723 5230000
1 browser httparse-rustc 3849220 3755203 5230000
1 browser ours-rustc 32553701 30277993 5230000
1 browser ours-rattle 19641975 18792818 5230000
1 browser iron 10339825 9390360 5230000
1 browser praxis 13286613 12691278 5230000
1 browser kelly 64925196 56427361 5230000
1 response hyper-rustc 9436019 9144033 2170000
1 response httparse-rustc 2654392 2572034 2170000
1 response ours-rustc 17285081 16073701 2170000
1 response ours-rattle 12427076 10633647 2170000
1 response praxis 8453948 7841423 2170000
1 chunks-64 hyper-rustc 47433165 45671571 6553600
1 chunks-64 httparse-rustc 2181589 1982339 6553600
1 chunks-64 ours-rustc 7619645 7168676 6553600
1 chunks-64 ours-rattle 4816301 3561322 6553600
1 chunks-64 iron 723736 656743 6553600
1 chunks-64 praxis 2391904 2071345 6553600
1 chunks-16k hyper-rustc 111670579 104464819 104857600
1 chunks-16k httparse-rustc 2686513 2470711 104857600
1 chunks-16k ours-rustc 9665201 7308743 104857600
1 chunks-16k ours-rattle 8354613 7889083 104857600
1 chunks-16k iron 92868 90143 104857600
1 chunks-16k praxis 6318050 5745341 104857600
2 small hyper-rustc 4316283 4218488 360000
2 small httparse-rustc 1475433 1449901 360000
2 small ours-rustc 6646223 5523890 360000
2 small ours-rattle 4100253 4044807 360000
2 small iron 1095596 1030690 360000
2 small praxis 3287133 2603932 360000
2 small kelly 8820582 8334860 360000
2 browser hyper-rustc 14129646 13825849 5230000
2 browser httparse-rustc 5346549 3749728 5230000
2 browser ours-rustc 36034286 31144350 5230000
2 browser ours-rattle 21774604 19737903 5230000
2 browser iron 10506805 9579015 5230000
2 browser praxis 14774935 12969933 5230000
2 browser kelly 65678886 52659114 5230000
2 response hyper-rustc 9704356 8908987 2170000
2 response httparse-rustc 2511303 2458517 2170000
2 response ours-rustc 19868934 15528166 2170000
2 response ours-rattle 11540494 10691904 2170000
2 response praxis 9015717 8317236 2170000
2 chunks-64 hyper-rustc 56160835 52268149 6553600
2 chunks-64 httparse-rustc 2373621 2137555 6553600
2 chunks-64 ours-rustc 7994054 7734700 6553600
2 chunks-64 ours-rattle 5704298 4229061 6553600
2 chunks-64 iron 750910 713463 6553600
2 chunks-64 praxis 2077208 2042205 6553600
2 chunks-16k hyper-rustc 101055123 89437177 104857600
2 chunks-16k httparse-rustc 2761463 2521746 104857600
2 chunks-16k ours-rustc 7945092 7272614 104857600
2 chunks-16k ours-rattle 8869530 7463417 104857600
2 chunks-16k iron 99156 91225 104857600
2 chunks-16k praxis 6178653 5837644 104857600
3 small hyper-rustc 4655309 4114216 360000
3 small httparse-rustc 2025518 1553547 360000
3 small ours-rustc 5419067 5355013 360000
3 small ours-rattle 4422212 3983575 360000
3 small iron 1918701 1002510 360000
3 small praxis 4680813 2810167 360000
3 small kelly 8952129 8376242 360000
3 browser hyper-rustc 18643018 14697352 5230000
3 browser httparse-rustc 3816880 3784759 5230000
3 browser ours-rustc 40956269 32341796 5230000
3 browser ours-rattle 22336457 20331706 5230000
3 browser iron 10979108 10221277 5230000
3 browser praxis 13996515 13330379 5230000
3 browser kelly 58524891 50917237 5230000
3 response hyper-rustc 9576792 9099691 2170000
3 response httparse-rustc 2751106 2512497 2170000
3 response ours-rustc 16961510 15464077 2170000
3 response ours-rattle 13701613 11235750 2170000
3 response praxis 9310621 8778266 2170000
3 chunks-64 hyper-rustc 56076839 47067610 6553600
3 chunks-64 httparse-rustc 2346634 2040038 6553600
3 chunks-64 ours-rustc 7407479 7168855 6553600
3 chunks-64 ours-rattle 4023278 3439252 6553600
3 chunks-64 iron 786710 657224 6553600
3 chunks-64 praxis 1970972 1880567 6553600
3 chunks-16k hyper-rustc 110300306 90685828 104857600
3 chunks-16k httparse-rustc 3018716 2905944 104857600
3 chunks-16k ours-rustc 8415712 8043198 104857600
3 chunks-16k ours-rattle 8747559 8473367 104857600
3 chunks-16k iron 107760 96681 104857600
3 chunks-16k praxis 6517075 6198162 104857600
4 small hyper-rustc 4623643 4554356 360000
4 small httparse-rustc 1766846 1610075 360000
4 small ours-rustc 6250632 6089145 360000
4 small ours-rattle 6203583 4489285 360000
4 small iron 2533364 1348909 360000
4 small praxis 3160666 2994410 360000
4 small kelly 9829318 9432906 360000
4 browser hyper-rustc 16727386 16484939 5230000
4 browser httparse-rustc 4732606 4477583 5230000
4 browser ours-rustc 38816486 37596930 5230000
4 browser ours-rattle 21899112 20670616 5230000
4 browser iron 9917936 9604627 5230000
4 browser praxis 13207957 12690428 5230000
4 browser kelly 68010549 51086800 5230000
4 response hyper-rustc 11057450 8739325 2170000
4 response httparse-rustc 2940163 2442726 2170000
4 response ours-rustc 18150050 15083865 2170000
4 response ours-rattle 12603474 11344708 2170000
4 response praxis 9824422 7798977 2170000
4 chunks-64 hyper-rustc 62454446 47285884 6553600
4 chunks-64 httparse-rustc 2931838 2026238 6553600
4 chunks-64 ours-rustc 7801655 7353970 6553600
4 chunks-64 ours-rattle 5626757 4138042 6553600
4 chunks-64 iron 720748 673751 6553600
4 chunks-64 praxis 2121857 1930452 6553600
4 chunks-16k hyper-rustc 141602972 101946831 104857600
4 chunks-16k httparse-rustc 3386401 3081399 104857600
4 chunks-16k ours-rustc 9655154 8803139 104857600
4 chunks-16k ours-rattle 9440400 8599033 104857600
4 chunks-16k iron 113515 98175 104857600
4 chunks-16k praxis 7472445 6526380 104857600
5 small hyper-rustc 5028646 4291716 360000
5 small httparse-rustc 1552726 1491109 360000
5 small ours-rustc 6173834 5533177 360000
5 small ours-rattle 6390460 4113824 360000
5 small iron 1065707 1003853 360000
5 small praxis 3851971 2648937 360000
5 small kelly 11950695 8382273 360000
5 browser hyper-rustc 19154563 14519416 5230000
5 browser httparse-rustc 3875051 3823660 5230000
5 browser ours-rustc 35245770 32103985 5230000
5 browser ours-rattle 20217742 19623269 5230000
5 browser iron 10130715 9339827 5230000
5 browser praxis 13418116 13265770 5230000
5 browser kelly 59831877 50775893 5230000
5 response hyper-rustc 8887891 8749834 2170000
5 response httparse-rustc 2478693 2440894 2170000
5 response ours-rustc 15213247 14920070 2170000
5 response ours-rattle 10773160 10212525 2170000
5 response praxis 8028371 7909398 2170000
5 chunks-64 hyper-rustc 58389611 49317525 6553600
5 chunks-64 httparse-rustc 2161695 2135494 6553600
5 chunks-64 ours-rustc 9418558 8252560 6553600
5 chunks-64 ours-rattle 4220832 3928887 6553600
5 chunks-64 iron 764774 738149 6553600
5 chunks-64 praxis 2191710 2113536 6553600
5 chunks-16k hyper-rustc 101918798 89150803 104857600
5 chunks-16k httparse-rustc 2525493 2389583 104857600
5 chunks-16k ours-rustc 8240398 7248612 104857600
5 chunks-16k ours-rattle 7741331 7401428 104857600
5 chunks-16k iron 89155 84484 104857600
5 chunks-16k praxis 6228674 5661679 104857600
6 small hyper-rustc 4836237 3976145 360000
6 small httparse-rustc 1423290 1313021 360000
6 small ours-rustc 5557386 5250153 360000
6 small ours-rattle 4258487 3871561 360000
6 small iron 1186284 1055750 360000
6 small praxis 3374838 2578312 360000
6 small kelly 8419714 8140786 360000
6 browser hyper-rustc 18816139 14009634 5230000
6 browser httparse-rustc 3817659 3748467 5230000
6 browser ours-rustc 32927039 31428825 5230000
6 browser ours-rattle 21484498 19442736 5230000
6 browser iron 9470759 9301789 5230000
6 browser praxis 13470941 12724726 5230000
6 browser kelly 57813197 51248918 5230000
6 response hyper-rustc 10301510 9286074 2170000
6 response httparse-rustc 2645419 2599337 2170000
6 response ours-rustc 17244520 16185428 2170000
6 response ours-rattle 11527659 10968310 2170000
6 response praxis 8603197 8166177 2170000
6 chunks-64 hyper-rustc 49535051 46173629 6553600
6 chunks-64 httparse-rustc 2063017 2018681 6553600
6 chunks-64 ours-rustc 8593847 7111874 6553600
6 chunks-64 ours-rattle 3723463 3426585 6553600
6 chunks-64 iron 683780 654346 6553600
6 chunks-64 praxis 1974386 1917776 6553600
6 chunks-16k hyper-rustc 106743255 97275398 104857600
6 chunks-16k httparse-rustc 3009711 2586098 104857600
6 chunks-16k ours-rustc 7800522 7235063 104857600
6 chunks-16k ours-rattle 8641993 7879612 104857600
6 chunks-16k iron 139825 102420 104857600
6 chunks-16k praxis 6570627 5898245 104857600
7 small hyper-rustc 4077476 4027015 360000
7 small httparse-rustc 1559049 1469094 360000
7 small ours-rustc 5413819 5373575 360000
7 small ours-rattle 5127859 4154077 360000
7 small iron 1019120 976333 360000
7 small praxis 2536762 2486786 360000
7 small kelly 8190762 8070704 360000
7 browser hyper-rustc 14118328 13287478 5230000
7 browser httparse-rustc 3647828 3578842 5230000
7 browser ours-rustc 30549442 29626425 5230000
7 browser ours-rattle 19528361 18307009 5230000
7 browser iron 9206513 9067814 5230000
7 browser praxis 14218965 12826858 5230000
7 browser kelly 51927540 50291404 5230000
7 response hyper-rustc 9569944 8767692 2170000
7 response httparse-rustc 2459445 2427453 2170000
7 response ours-rustc 14983069 14823821 2170000
7 response ours-rattle 10030475 9931008 2170000
7 response praxis 7502040 7418188 2170000
7 chunks-64 hyper-rustc 47512231 44232655 6553600
7 chunks-64 httparse-rustc 2686970 1939991 6553600
7 chunks-64 ours-rustc 11275194 7490931 6553600
7 chunks-64 ours-rattle 4065285 3446649 6553600
7 chunks-64 iron 682328 655423 6553600
7 chunks-64 praxis 1994018 1904263 6553600
7 chunks-16k hyper-rustc 134351066 101378467 104857600
7 chunks-16k httparse-rustc 2728616 2645424 104857600
7 chunks-16k ours-rustc 9183551 7548877 104857600
7 chunks-16k ours-rattle 8710066 7836545 104857600
7 chunks-16k iron 122528 96866 104857600
7 chunks-16k praxis 7612410 6367112 104857600
```
