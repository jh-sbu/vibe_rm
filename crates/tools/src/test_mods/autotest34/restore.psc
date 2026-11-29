; restore: potions and a healing spell side by side, with casters that
; cast. autotest33: potions are drunk on reaching bleedout
; (fBleedoutDefault 0.15), then every 3 s while below about 0.25 to 0.3;
; its level 1 healer (HealerLowBase, no combat style of its own) never cast.
; The Vigilant (a magic combat style) heals below about 0.16 to 0.18 and
; stops near 0.25 (known_ambiguities/npc-healing.md). Three kinds, at
; 400 health, HealRate 0, hurt to 0.30, 0.25, 0.22, 0.20, 0.18, 0.16 or
; 0.15, against a level 1 swordsman held by SetRestrained (no blows): k =
; i % 3, 0 the potion fighter (three RestoreHealth01), 1 a level 1 healer
; like HealerLowBase but of the vanilla csHumanMagic style
; (HealerMagicBase), 2 the Vigilant copy with the logger (the positive
; control); the casters with 300 magicka. Pens 0-20 (fraction i / 3); 21-25
; empty. 30 s. Per pen, from the actor's logger: each cast (potion or
; spell) and bleedout with when and the health fraction then, and its own
; poll of IsCastingLeft and IsCastingRight, each start and stop with when
; and the health then (concentration spells stop when it stops); from this
; script, the most health read every 2 s and the health at the end.
Float Function RestoreFrom(Int i)
    Int k = i / 3
    If k == 0
        return 0.30
    ElseIf k == 1
        return 0.25
    ElseIf k == 2
        return 0.22
    ElseIf k == 3
        return 0.20
    ElseIf k == 4
        return 0.18
    ElseIf k == 5
        return 0.16
    EndIf
    return 0.15
EndFunction

String Function RestoreKind(Int i)
    Int k = i % 3
    If k == 0
        return "potions"
    ElseIf k == 1
        return "magic healer"
    EndIf
    return "Vigilant"
EndFunction

String Function TestRestore()
    Actor[] a = new Actor[21]
    Actor[] o = new Actor[21]
    Float[] most = new Float[21]
    Int i = 0
    While i < 21
        Int k = i % 3
        If k == 0
            a[i] = SpawnPen(PotionFighterBase, i, 0.0, -100.0)
        ElseIf k == 1
            a[i] = SpawnPen(HealerMagicBase, i, 0.0, -100.0)
        Else
            a[i] = SpawnPen(VigilantLogBase, i, 0.0, -150.0)
        EndIf
        o[i] = SpawnPen(LowFighterBase, i, 0.0, 150.0)
        Tough(o[i])
        o[i].SetRestrained(true)
        i += 1
    EndWhile
    Utility.Wait(1.5)
    i = 0
    While i < 21
        Actor n = a[i]
        n.SetActorValue("Health", 400.0)
        n.RestoreActorValue("Health", 10000.0)
        n.ForceActorValue("HealRate", 0.0)
        If i % 3 != 0
            n.ForceActorValue("Magicka", 300.0)
            n.RestoreActorValue("Magicka", 1000.0)
        EndIf
        i += 1
    EndWhile
    Utility.Wait(0.5)
    i = 0
    While i < 21
        Actor n = a[i]
        VrmAt21ActorLog al = n as VrmAt21ActorLog
        n.DamageActorValue("Health", n.GetActorValueMax("Health") * (1.0 - RestoreFrom(i)))
        al.MarkCastsWithHealth()
        al.LimitCasts(6)
        al.WatchCasting(30.0)
        most[i] = n.GetActorValuePercentage("Health")
        Fight(n, o[i])
        i += 1
    EndWhile
    ; The most health each reaches, read every 2 s (21 reads: about a
    ; second late, as this script's calls go).
    Float t0 = Now()
    While Now() - t0 < 30.0
        Utility.Wait(2.0)
        i = 0
        While i < 21
            Float h = a[i].GetActorValuePercentage("Health")
            If h > most[i]
                most[i] = h
            EndIf
            i += 1
        EndWhile
    EndWhile
    String head = "400 health, hurt, against a restrained one, 30 s; casts @s/health (potion #" + PotionHealth.GetFormID() + "); casting L/R+ (spell) and - by its poll; most health; end:\n"
    String r = head
    RestorePage2 = "(page 2) " + head
    RestorePage3 = "(page 3) " + head
    RestorePage4 = "(page 4) " + head
    i = 0
    While i < 21
        Actor n = a[i]
        VrmAt21ActorLog al = n as VrmAt21ActorLog
        String line = "  " + Where(i) + " " + RestoreKind(i) + " from " + Num(RestoreFrom(i)) + ": " + al.TakeCasts() + "; " + al.CastingLine() + "; most " + Num(most[i]) + ", end " + Num(n.GetActorValuePercentage("Health"))
        If i % 3 == 0
            line += ", potions left " + n.GetItemCount(PotionHealth)
        Else
            line += ", magicka " + Num(n.GetActorValue("Magicka"))
        EndIf
        line += "\n"
        If i < 6
            r += line
        ElseIf i < 12
            RestorePage2 += line
        ElseIf i < 18
            RestorePage3 += line
        Else
            RestorePage4 += line
        EndIf
        i += 1
    EndWhile
    i = 0
    While i < 21
        a[i].StopCombat()
        o[i].StopCombat()
        Gone(a[i])
        Gone(o[i])
        i += 1
    EndWhile
    SweepPens(IronSword, 26)
    return r
EndFunction

String Function TestRestoreMore()
    return RestorePage2
EndFunction

String Function TestRestoreMore2()
    return RestorePage3
EndFunction

String Function TestRestoreLast()
    return RestorePage4
EndFunction
