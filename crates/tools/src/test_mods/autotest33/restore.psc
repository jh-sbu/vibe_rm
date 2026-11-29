; autotest33: restoring health, by potion or by spell. autotest31: potions
; first at about 0.15 to 0.17, none at 0.30 in 40 s, a second about 3 s
; after while below about 0.25. The Vigilant heals below about 0.18 and
; stops near 0.25 (autotest28, 30; known_ambiguities/npc-healing.md).
; Whether one rule starts and stops both shows side by side: a level 1
; swordsman with three RestoreHealth01 (PotionFighterBase), or the same
; with the Healing spell instead (HealerLowBase, 300 magicka), 400 health,
; HealRate 0, hurt to 0.30, 0.25, 0.22, 0.20, 0.18 or 0.15, against a
; level 1 swordsman held by SetRestrained (no blows: autotest31's held
; pens took none). Pens 0-23: fraction (i / 2) % 6, kind i % 2 (potion,
; spell), each pair twice; 24, 25 empty. 30 s. Per pen: each cast (potion
; or spell) with when and the health it began at, the most health reached
; after the first, the health at the end.
Float Function RestoreFrom(Int i)
    Int k = (i / 2) % 6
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
    EndIf
    return 0.15
EndFunction

String Function TestRestore()
    Actor[] a = new Actor[24]
    Actor[] o = new Actor[24]
    Float[] most = new Float[24]
    Int i = 0
    While i < 24
        If i % 2 == 0
            a[i] = SpawnPen(PotionFighterBase, i, 0.0, -100.0)
        Else
            a[i] = SpawnPen(HealerLowBase, i, 0.0, -100.0)
        EndIf
        o[i] = SpawnPen(LowFighterBase, i, 0.0, 150.0)
        Tough(o[i])
        o[i].SetRestrained(true)
        i += 1
    EndWhile
    Utility.Wait(1.5)
    i = 0
    While i < 24
        Actor n = a[i]
        n.SetActorValue("Health", 400.0)
        n.RestoreActorValue("Health", 10000.0)
        n.ForceActorValue("HealRate", 0.0)
        If i % 2 == 1
            n.ForceActorValue("Magicka", 300.0)
            n.RestoreActorValue("Magicka", 1000.0)
        EndIf
        i += 1
    EndWhile
    Utility.Wait(0.5)
    i = 0
    While i < 24
        Actor n = a[i]
        n.DamageActorValue("Health", n.GetActorValueMax("Health") * (1.0 - RestoreFrom(i)))
        (n as VrmAt21ActorLog).MarkCastsWithHealth()
        most[i] = n.GetActorValuePercentage("Health")
        Fight(n, o[i])
        i += 1
    EndWhile
    ; The most health each reaches, read every 2 s (24 reads: about a
    ; second late, as this script's calls go).
    Float t0 = Now()
    While Now() - t0 < 30.0
        Utility.Wait(2.0)
        i = 0
        While i < 24
            Float h = a[i].GetActorValuePercentage("Health")
            If h > most[i]
                most[i] = h
            EndIf
            i += 1
        EndWhile
    EndWhile
    String head = "a level 1 swordsman, 400 health, hurt, against a restrained one, 30 s; casts @s/health at the cast (potion #" + PotionHealth.GetFormID() + "); the most health reached; at the end:\n"
    String r = head
    RestorePage2 = "(the restore test's second page) " + head
    i = 0
    While i < 24
        Actor n = a[i]
        String kind = "potions"
        If i % 2 == 1
            kind = "Healing, magicka " + Num(n.GetActorValue("Magicka"))
        EndIf
        String line = "  " + Where(i) + " " + kind + " from " + Num(RestoreFrom(i)) + ": " + (n as VrmAt21ActorLog).TakeCasts() + "; most " + Num(most[i]) + ", end " + Num(n.GetActorValuePercentage("Health"))
        If i % 2 == 0
            line += ", potions left " + n.GetItemCount(PotionHealth)
        EndIf
        line += "\n"
        If i < 12
            r += line
        Else
            RestorePage2 += line
        EndIf
        i += 1
    EndWhile
    i = 0
    While i < 24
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
