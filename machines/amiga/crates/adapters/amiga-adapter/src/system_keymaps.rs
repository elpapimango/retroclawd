//! What each key types under the keymaps Workbench 1.3 loads with `SetMap`, by the names of their files. Kickstart itself has only
//! the American one. Read from the files in `devs:keymaps`; a key is its raw code in hexadecimal, `s` with Shift, `a` with Alt, and
//! `x:y` is the dead key `x` before the key `y`.
#![cfg_attr(rustfmt, rustfmt_skip)]

use std::collections::BTreeMap;

use adapter_api::typed_keys::{Stroke, Typed, TypedKeys};

/// The American keymap, on which the others are written.
const USA: &str = "\
    !01s \"2As #03s $04s %05s &07s '2A (09s )0As *08s +0Cs ,38 -0B .39 /3A 00A 101 202 303 404 505 606 707 808 \
    909 :29s ;29 <38s =0C >39s ?3As @02s A20s B35s C33s D22s E12s F23s G24s H25s I17s J26s K27s L28s M37s \
    N36s O18s P19s Q10s R13s S21s T14s U16s V34s W11s X32s Y15s Z31s [1A \\0D ]1B ^06s _0Bs `00 a20 b35 c33 \
    d22 e12 f23 g24 h25 i17 j26 k27 l28 m37 n36 o18 p19 q10 r13 s21 t14 u16 v34 w11 x32 y15 z31 {1As |0Ds \
    }1Bs ~00s";

/// The rest: only what differs from the American one.
pub const NATIONAL: [(&str, &str); 12] = [
    ("s", "\
        \"02s #03sa &06s '2B (08s )09s *0D +0B -3A /07s :39s ;29a <30 =0As >30s ?0Bs @02sa [1Aa \\0Da ]1Ba ^0Ds \
        _3As {1Asa |0Dsa }1Bsa ¡17a ¢04a £03s ¤15a ¥15sa ¦17sa §21sa ¨1B:40 ©12a ª34a «09a ¬31sa ®13a ¯36sa °11a \
        ±31a ²02a ³03a ´2Aa µ16a ¶19a ·08a ¸37a ¹01a º35a »0Aa ¼05a ½06a ¾07a ¿37sa À0Cs:20s Á0C:20s Â1Bs:20s \
        Ã26a:20s Ä2As Å1As Æ20sa Ç33sa È0Cs:12s É0C:12s Ê1Bs:12s Ë1B:12s Ì0Cs:17s Í0C:17s Î1Bs:17s Ï1B:17s Ð22sa \
        Ñ26a:36s Ò0Cs:18s Ó0C:18s Ô1Bs:18s Õ26a:18s Ö29s ×32a Ø18sa Ù0Cs:16s Ú0C:16s Û1Bs:16s Ü2Bsa Ý0C:15s Þ14sa \
        ß21a à0Cs:20 á0C:20 â1Bs:20 ã26a:20 ä2A å1A æ20a ç33a è0Cs:12 é0C:12 ê1Bs:12 ë1B:12 ì0Cs:17 í0C:17 \
        î1Bs:17 ï1B:17 ð22a ñ26a:36 ò0Cs:18 ó0C:18 ô1Bs:18 õ26a:18 ö29 ÷32sa ø18a ù0Cs:16 ú0C:16 û1Bs:16 ü2Ba \
        ý0C:15 þ14a ÿ1B:15"),
    ("d", "\
        \"02s #2B &06s '2Aa (08s )09s *1Bs +1B -3A /07s :39s ;29a <30 =0As >30s ?0Bs @02a Y31s Z15s [1Aa ]1Ba ^2Bs \
        _3As y31 z15 {1Asa }1Bsa ¡17a ¢04sa £28a ¤15a ¥15sa ¦17sa §03s ¨27a:40 ©12a ª34a «09a ¬31sa ®13a ¯36sa \
        °04a ±31a ²02sa ³03a ´0C:40 µ16a ¶19a ·08a ¸37a ¹01a º35a »0Aa ¼05a ½06a ¾07a ¿37sa À0Cs:20s Á0C:20s \
        Â25a:20s Ã26a:20s Ä2As Å10sa Æ20sa Ç33sa È0Cs:12s É0C:12s Ê25a:12s Ë27a:12s Ì0Cs:17s Í0C:17s Î25a:17s \
        Ï27a:17s Ð22sa Ñ26a:36s Ò0Cs:18s Ó0C:18s Ô25a:18s Õ26a:18s Ö29s ×32a Ø18sa Ù0Cs:16s Ú0C:16s Û25a:16s Ü1As \
        Ý0C:31s Þ14sa ß0B à0Cs:20 á0C:20 â25a:20 ã26a:20 ä2A å10a æ20a ç33a è0Cs:12 é0C:12 ê25a:12 ë27a:12 \
        ì0Cs:17 í0C:17 î25a:17 ï27a:17 ð22a ñ26a:36 ò0Cs:18 ó0C:18 ô25a:18 õ26a:18 ö29 ÷32sa ø18a ù0Cs:16 ú0C:16 \
        û25a:16 ü1A ý0C:31 þ14a ÿ27a:31"),
    ("dk", "\
        \"02s $04sa &06s '2B (08s )09s *2Bs +0B -3A /07s :39s ;29a <30 =0As >30s ?0Bs @02sa [1Aa ]1Ba ^1B _3As \
        {1Asa }1Bsa ¡17a ¢04a £28a ¤04s ¥15sa ¦17sa §21sa ¨27a:40 ©12a ª34a «09a ¬31sa ®13a ¯36sa °11a ±31a ²02a \
        ³03a ´0C:40 µ16a ¶19a ·08a ¸37a ¹01a º35a »0Aa ¼05a ½06a ¾07a ¿37sa À0Cs:20s Á0C:20s Â25a:20s Ã26a:20s \
        Ä27a:20s Å1As Æ29s Ç33sa È0Cs:12s É0C:12s Ê25a:12s Ë27a:12s Ì0Cs:17s Í0C:17s Î25a:17s Ï27a:17s Ð22sa \
        Ñ26a:36s Ò0Cs:18s Ó0C:18s Ô25a:18s Õ26a:18s Ö27a:18s ×32a Ø2As Ù0Cs:16s Ú0C:16s Û25a:16s Ü27a:16s Ý0C:15s \
        Þ14sa ß21a à0Cs:20 á0C:20 â25a:20 ã26a:20 ä27a:20 å1A æ29 ç33a è0Cs:12 é0C:12 ê25a:12 ë27a:12 ì0Cs:17 \
        í0C:17 î25a:17 ï27a:17 ð22a ñ26a:36 ò0Cs:18 ó0C:18 ô25a:18 õ26a:18 ö27a:18 ÷32sa ø2A ù0Cs:16 ú0C:16 \
        û25a:16 ü27a:16 ý0C:15 þ14a ÿ27a:15"),
    ("n", "\
        \"02s #03sa &06s '2B (08s )09s *2Bs +0B -3A /07s :39s ;29a <30 =0As >30s ?0Bs @02sa [1Aa ]1Ba ^06sa _3As \
        {1Asa }1Bsa ¡17a ¢04a £03s ¤15a ¥15sa ¦17sa §21sa ¨1B:40 ©12a ª34a «09a ¬31sa ®13a ¯36sa °11a ±31a ²02a \
        ³03a ´0C:40 µ16a ¶19a ·08a ¸37a ¹01a º35a »0Aa ¼05a ½06a ¾07a ¿37sa À0Cs:20s Á0C:20s Â1Bs:20s Ã26a:20s \
        Ä1B:20s Å1As Æ2As Ç33sa È0Cs:12s É0C:12s Ê1Bs:12s Ë1B:12s Ì0Cs:17s Í0C:17s Î1Bs:17s Ï1B:17s Ð22sa \
        Ñ26a:36s Ò0Cs:18s Ó0C:18s Ô1Bs:18s Õ26a:18s Ö1B:18s ×32a Ø29s Ù0Cs:16s Ú0C:16s Û1Bs:16s Ü1B:16s Ý0C:15s \
        Þ14sa ß21a à0Cs:20 á0C:20 â1Bs:20 ã26a:20 ä1B:20 å1A æ2A ç33a è0Cs:12 é0C:12 ê1Bs:12 ë1B:12 ì0Cs:17 \
        í0C:17 î1Bs:17 ï1B:17 ð22a ñ26a:36 ò0Cs:18 ó0C:18 ô1Bs:18 õ26a:18 ö1B:18 ÷32sa ø29 ù0Cs:16 ú0C:16 û1Bs:16 \
        ü1B:16 ý0C:15 þ14a ÿ1B:15"),
    ("f", "\
        !08 \"03 #03sa $1B %2As &01 '04 (05 )0B *1Bs +3As ,37 -0C .38s /39s 00As 101s 202s 303s 404s 505s 606s \
        707s 808s 909s :39 ;38 <30 =3A >30s ?37s @02sa A10s M29s Q20s W31s Z11s [1Aa ]1Ba ^06sa _0Cs a10 m29 q20 \
        w31 z11 {1Asa }1Bsa ¡17a ¢04a £28a ¤15a ¥15sa ¦17sa §06 ¨1As:40 ©12a ª34a «09a ¬31sa ®13a ¯36sa °0Bs ±31a \
        ²02a ³03a ´23a:40 µ2B ¶19a ·08a ¸37a ¹01a º35a »0Aa ¼05a ½06a ¾07a ¿37sa À24a:10s Á23a:10s Â1A:10s \
        Ã26a:10s Ä1As:10s Å10sa Æ20sa Ç33sa È24a:12s É23a:12s Ê1A:12s Ë1As:12s Ì24a:17s Í23a:17s Î1A:17s Ï1As:17s \
        Ð22sa Ñ26a:36s Ò24a:18s Ó23a:18s Ô1A:18s Õ26a:18s Ö1As:18s ×32a Ø18sa Ù24a:16s Ú23a:16s Û1A:16s Ü1As:16s \
        Ý23a:15s Þ14sa ß21a à0A á23a:10 â1A:10 ã26a:10 ä1As:10 å10a æ20a ç09 è07 é02 ê1A:12 ë1As:12 ì24a:17 \
        í23a:17 î1A:17 ï1As:17 ð22a ñ26a:36 ò24a:18 ó23a:18 ô1A:18 õ26a:18 ö1As:18 ÷32sa ø18a ù2A ú23a:16 û1A:16 \
        ü1As:16 ý23a:15 þ14a ÿ1As:15"),
    ("e", "\
        !39s \"3As '3A /06s :2As ;2A <30 >30s ?38s @02sa [1Aa ]1Ba ^06sa {1Asa }1Bsa ¡01s ¢04a £28a ¤15a ¥15sa \
        ¦17sa §21sa ¨1As:40 ©12a ª2Ba «09a ¬31sa ®13a ¯36sa °11a ±31a ²02a ³03a ´1A:40 µ16a ¶19a ·08a ¸37a ¹01a \
        º35a »0Aa ¼05a ½06a ¾07a ¿02s À1B:20s Á1A:20s Â1Bs:20s Ã26a:20s Ä1As:20s Å10sa Æ20sa Ç2Bs È1B:12s É1A:12s \
        Ê1Bs:12s Ë1As:12s Ì1B:17s Í1A:17s Î1Bs:17s Ï1As:17s Ð22sa Ñ29s Ò1B:18s Ó1A:18s Ô1Bs:18s Õ26a:18s Ö1As:18s \
        ×32a Ø18sa Ù1B:16s Ú1A:16s Û1Bs:16s Ü1As:16s Ý1A:15s Þ14sa ß21a à1B:20 á1A:20 â1Bs:20 ã26a:20 ä1As:20 \
        å10a æ20a ç2B è1B:12 é1A:12 ê1Bs:12 ë1As:12 ì1B:17 í1A:17 î1Bs:17 ï1As:17 ð22a ñ29 ò1B:18 ó1A:18 ô1Bs:18 \
        õ26a:18 ö1As:18 ÷32sa ø18a ù1B:16 ú1A:16 û1Bs:16 ü1As:16 ý1A:15 þ14a ÿ1As:15"),
    ("i", "\
        \"02s #2As &06s '0B (08s )09s *1Bs +1B -3A /07s :39s ;29a <30 =0As >30s ?0Bs @29s Y31s Z15s [1Aa ]1Ba \
        ^06sa _3As y31 z15 {1Asa }1Bsa ¡17a ¢04a £03s ¤15a ¥15sa ¦17sa §2Bs ¨27a:40 ©12a ª34a «09a ¬31sa ®13a \
        ¯36sa °11a ±31a ²02a ³03a ´23a:40 µ16a ¶19a ·08a ¸37a ¹01a º35a »0Aa ¼05a ½06a ¾07a ¿37sa À24a:20s \
        Á23a:20s Â0Cs:20s Ã26a:20s Ä27a:20s Å10sa Æ20sa Ç33sa È24a:12s É23a:12s Ê0Cs:12s Ë27a:12s Ì24a:17s \
        Í23a:17s Î0Cs:17s Ï27a:17s Ð22sa Ñ26a:36s Ò24a:18s Ó23a:18s Ô0Cs:18s Õ26a:18s Ö27a:18s ×32a Ø18sa \
        Ù24a:16s Ú23a:16s Û0Cs:16s Ü27a:16s Ý23a:31s Þ14sa ß21a à2A á23a:20 â0Cs:20 ã26a:20 ä27a:20 å10a æ20a \
        ç33a è1A é1As ê0Cs:12 ë27a:12 ì0C í23a:17 î0Cs:17 ï27a:17 ð22a ñ26a:36 ò29 ó23a:18 ô0Cs:18 õ26a:18 \
        ö27a:18 ÷32sa ø18a ù2B ú23a:16 û0Cs:16 ü27a:16 ý23a:31 þ14a ÿ27a:31"),
    ("is", "\
        \"02s &06s '1B (08s )09s *2Bs +2B -0C /07s :39s ;29a <30 =0As >30s ?1Bs @02sa [1Aa ]1Ba ^06sa _0Cs {1Asa \
        }1Bsa ¡17a ¢04a £28a ¤15a ¥15sa ¦17sa §21sa ¨27a:40 ©12a ª34a «09a ¬31sa ®13a ¯36sa °11a ±31a ²02a ³03a \
        ´2A:40 µ16a ¶19a ·08a ¸37a ¹01a º35a »0Aa ¼05a ½06a ¾07a ¿37sa À24a:20s Á2A:20s Â25a:20s Ã26a:20s \
        Ä27a:20s Å10sa Æ29s Ç33sa È24a:12s É2A:12s Ê25a:12s Ë27a:12s Ì24a:17s Í2A:17s Î25a:17s Ï27a:17s Ð1As \
        Ñ26a:36s Ò24a:18s Ó2A:18s Ô25a:18s Õ26a:18s Ö0Bs ×32a Ø18sa Ù24a:16s Ú2A:16s Û25a:16s Ü27a:16s Ý2A:15s \
        Þ3As ß21a à24a:20 á2A:20 â25a:20 ã26a:20 ä27a:20 å10a æ29 ç33a è24a:12 é2A:12 ê25a:12 ë27a:12 ì24a:17 \
        í2A:17 î25a:17 ï27a:17 ð1A ñ26a:36 ò24a:18 ó2A:18 ô25a:18 õ26a:18 ö0B ÷32sa ø18a ù24a:16 ú2A:16 û25a:16 \
        ü27a:16 ý2A:15 þ3A ÿ27a:15"),
    ("ch1", "\
        !1Bs \"02s #03sa $2B &06s '0B (08s )09s *03s +01s -3A /07s :39s ;29a <30 =0As >30s ?0Bs @02sa Y31s Z15s \
        [1Aa ]1Ba ^06sa _3As y31 z15 {1Asa }1Bsa ~00sa ¡17a ¢04a £28a ¤15a ¥15sa ¦17sa §05sa ¨1B:40 ©12a ª34a \
        «09a ¬31sa ®13a ¯36sa °11a ±31a ²02a ³03a ´23a:40 µ16a ¶19a ·08a ¸37a ¹01a º35a »0Aa ¼05a ½06a ¾07a ¿37sa \
        À0Cs:20s Á23a:20s Â0C:20s Ã00s:20s Ä1B:20s Å10sa Æ20sa Ç33sa È0Cs:12s É23a:12s Ê0C:12s Ë1B:12s Ì0Cs:17s \
        Í23a:17s Î0C:17s Ï1B:17s Ð22sa Ñ00s:36s Ò0Cs:18s Ó23a:18s Ô0C:18s Õ00s:18s Ö1B:18s ×32a Ø18sa Ù0Cs:16s \
        Ú23a:16s Û0C:16s Ü1B:16s Ý23a:31s Þ14sa ß21a à2A á23a:20 â0C:20 ã00s:20 ä2As å10a æ20a ç04s è1A é29 \
        ê0C:12 ë1B:12 ì0Cs:17 í23a:17 î0C:17 ï1B:17 ð22a ñ00s:36 ò0Cs:18 ó23a:18 ô0C:18 õ00s:18 ö29s ÷32sa ø18a \
        ù0Cs:16 ú23a:16 û0C:16 ü1As ý23a:31 þ14a ÿ1B:31"),
    ("ch2", "\
        !1Bs \"02s #03sa $2B &06s '0B (08s )09s *03s +01s -3A /07s :39s ;29a <30 =0As >30s ?0Bs @02sa Y31s Z15s \
        [1Aa ]1Ba ^06sa _3As y31 z15 {1Asa }1Bsa ~00sa ¡17a ¢04a £28a ¤15a ¥15sa ¦17sa §05sa ¨1B:40 ©12a ª34a \
        «09a ¬31sa ®13a ¯36sa °11a ±31a ²02a ³03a ´23a:40 µ16a ¶19a ·08a ¸37a ¹01a º35a »0Aa ¼05a ½06a ¾07a ¿37sa \
        À0Cs:20s Á23a:20s Â0C:20s Ã00s:20s Ä1B:20s Å10sa Æ20sa Ç33sa È0Cs:12s É23a:12s Ê0C:12s Ë1B:12s Ì0Cs:17s \
        Í23a:17s Î0C:17s Ï1B:17s Ð22sa Ñ00s:36s Ò0Cs:18s Ó23a:18s Ô0C:18s Õ00s:18s Ö1B:18s ×32a Ø18sa Ù0Cs:16s \
        Ú23a:16s Û0C:16s Ü1B:16s Ý23a:31s Þ14sa ß21a à2As á23a:20 â0C:20 ã00s:20 ä2A å10a æ20a ç04s è1As é29s \
        ê0C:12 ë1B:12 ì0Cs:17 í23a:17 î0C:17 ï1B:17 ð22a ñ00s:36 ò0Cs:18 ó23a:18 ô0C:18 õ00s:18 ö29 ÷32sa ø18a \
        ù0Cs:16 ú23a:16 û0C:16 ü1A ý23a:31 þ14a ÿ1B:31"),
    ("cdn", "\
        \"02s &06s '08s *2Bs /07s ?2B @02sa \\00 ^06sa `00a {1Asa |00s }1Bsa ~0Ds ¡17a ¢04a £28a ¤15a ¥15sa ¦17sa \
        §21sa ¨0D:40 ©12a ª34a «09a ¬31sa ®13a ¯36sa °11a ±31a ²02a ³03a ´23a:40 µ16a ¶19a ·08a ¸37a ¹01a º35a \
        »0Aa ¼05a ½06a ¾07a ¿37sa À2A:20s Á23a:20s Â25a:20s Ã26a:20s Ä0D:20s Å10sa Æ20sa Ç30s È2A:12s É30 \
        Ê25a:12s Ë0D:12s Ì2A:17s Í23a:17s Î25a:17s Ï0D:17s Ð22sa Ñ26a:36s Ò2A:18s Ó23a:18s Ô25a:18s Õ26a:18s \
        Ö0D:18s ×32a Ø18sa Ù2A:16s Ú23a:16s Û25a:16s Ü0D:16s Ý23a:15s Þ14sa ß21a à2A:20 á23a:20 â25a:20 ã26a:20 \
        ä0D:20 å10a æ20a ç33a è2A:12 é3A ê25a:12 ë0D:12 ì2A:17 í23a:17 î25a:17 ï0D:17 ð22a ñ26a:36 ò2A:18 ó23a:18 \
        ô25a:18 õ26a:18 ö0D:18 ÷32sa ø18a ù2A:16 ú23a:16 û25a:16 ü0D:16 ý23a:15 þ14a ÿ0D:15"),
    ("gb", "\
        \"02s #2A '00 @2As `00a ¡17a ¢04a £03s ¤15a ¥15sa ¦17sa §21sa ¨27a:40 ©12a ª34a «09a ¬31sa ®13a ¯36sa °11a \
        ±31a ²02a ³03a ´23a:40 µ16a ¶19a ·08a ¸37a ¹01a º35a »0Aa ¼05a ½06a ¾07a ¿37sa À24a:20s Á23a:20s Â25a:20s \
        Ã26a:20s Ä27a:20s Å10sa Æ20sa Ç33sa È24a:12s É23a:12s Ê25a:12s Ë27a:12s Í23a:17s Î25a:17s Ï27a:17s Ð22sa \
        Ñ26a:36s Ò24a:18s Ó23a:18s Ô25a:18s Õ26a:18s Ö27a:18s ×32a Ø18sa Ù24a:16s Ú23a:16s Û25a:16s Ü27a:16s \
        Ý23a:15s Þ14sa ß21a à24a:20 á23a:20 â25a:20 ã26a:20 ä27a:20 å10a æ20a ç33a è24a:12 é23a:12 ê25a:12 \
        ë27a:12 ì24a:17 í23a:17 î25a:17 ï27a:17 ð22a ñ26a:36 ò24a:18 ó23a:18 ô25a:18 õ26a:18 ö27a:18 ÷32sa ø18a \
        ù24a:16 ú23a:16 û25a:16 ü27a:16 ý23a:15 þ14a ÿ27a:15"),
];

/// The raw codes of the left Shift and Alt keys, by the host's name for them.
const MODIFIERS: [(&str, u8); 2] = [("ShiftLeft", 0x60), ("AltLeft", 0x64)];

fn stroke(text: &str) -> Option<Stroke<u8>> {
    let key = u8::from_str_radix(text.get(..2)?, 16).ok()?;
    let modifiers = text[2..].chars().map(|m| MODIFIERS[usize::from(m == 'a')].1).collect();
    Some(Stroke { modifiers, key })
}

/// `c` and how it is typed, from one word of the tables above.
fn typed(word: &str) -> Option<(char, Typed<u8>)> {
    let c = word.chars().next()?;
    let keys = &word[c.len_utf8()..];
    let (dead, key) = match keys.split_once(':') {
        Some((dead, key)) => (Some(stroke(dead)?), key),
        None => (None, keys),
    };
    Some((c, Typed { dead, stroke: stroke(key)? }))
}

/// The keyboard under the keymap `name`.
pub fn keyboard(name: &str) -> Result<TypedKeys<u8>, String> {
    let own = match NATIONAL.iter().find(|(n, _)| *n == name) {
        Some((_, own)) => own,
        None if name == "usa" => "",
        None => return Err(format!("option \"system_keymap\": no keymap \"{name}\"")),
    };
    let words = USA.split_whitespace().chain(own.split_whitespace());
    let mut typing: BTreeMap<_, _> = words.filter_map(typed).collect();
    typing.extend(typed(" 40"));
    Ok(TypedKeys::new(typing, MODIFIERS.to_vec()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn presses(keymap: &str, c: char) -> String {
        let mut out = String::new();
        let name = format!("Char{:04X}", u32::from(c));
        let known = keyboard(keymap).unwrap().key(&name, true, &mut |k, down| {
            out += &format!("{}{k:02X}", if down { '+' } else { '-' });
        });
        assert!(known, "{keymap}: {c}");
        out
    }

    #[test]
    fn every_word_of_the_tables_is_read_and_every_keymap_types_ascii() {
        for (name, own) in NATIONAL.into_iter().chain([("usa", USA)]) {
            for word in own.split_whitespace() {
                assert!(typed(word).is_some(), "{name}: {word}");
            }
            let chars: String = keyboard(name).unwrap().key_names().into_iter().map(|k| k.chars).collect();
            for c in (' '..='~').filter(|c| !c.is_ascii_lowercase()) {
                assert!(chars.contains(c), "{name}: {c}");
            }
        }
        assert!(keyboard("klingon").is_err());
    }

    #[test]
    fn national_characters_are_on_their_own_keys() {
        assert_eq!(presses("s", 'å'), "+1A");
        assert_eq!(presses("s", '/'), "+60+07");
        assert_eq!(presses("s", 'É'), "+0C-0C+60+12");
        assert_eq!(presses("d", 'Z'), "+15");
        assert_eq!(presses("f", '1'), "+60+01");
        assert_eq!(presses("usa", '"'), "+60+2A");
    }
}
