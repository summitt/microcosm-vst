// ==== FUN_080b93dc @ 080b93dc ====

/* WARNING: Removing unreachable block (ram,0x080ba0e2) */
/* WARNING: Removing unreachable block (ram,0x080ba0ae) */
/* WARNING: Removing unreachable block (ram,0x080ba05a) */
/* WARNING: Removing unreachable block (ram,0x080b981c) */
/* WARNING: Removing unreachable block (ram,0x080b9524) */
/* WARNING: Removing unreachable block (ram,0x080b9514) */
/* WARNING: Removing unreachable block (ram,0x080b9fc2) */
/* WARNING: Removing unreachable block (ram,0x080b9512) */
/* WARNING: Removing unreachable block (ram,0x080b9516) */
/* WARNING: Removing unreachable block (ram,0x080b97d6) */
/* WARNING: Removing unreachable block (ram,0x080ba050) */
/* WARNING: Removing unreachable block (ram,0x080ba052) */
/* WARNING: Removing unreachable block (ram,0x080ba0ca) */
/* WARNING: Removing unreachable block (ram,0x080ba0f6) */
/* WARNING: Globals starting with '_' overlap smaller symbols at the same address */

void FUN_080b93dc(int *param_1,int param_2)

{
  bool bVar1;
  int iVar2;
  int iVar3;
  int iVar4;
  longlong lVar5;
  longlong lVar6;
  int iVar7;
  int5 iVar8;
  int5 iVar9;
  undefined *puVar10;
  undefined4 uVar11;
  float fVar12;
  undefined1 extraout_R1_B;
  uint uVar13;
  int iVar14;
  int iVar15;
  undefined1 uVar16;
  uint uVar17;
  int iVar18;
  int iVar19;
  int iVar20;
  int iVar21;
  int iVar22;
  int iVar23;
  int iVar24;
  int *piVar25;
  int *piVar26;
  int *piVar27;
  int *piVar28;
  int *piVar29;
  uint in_B0;
  uint uVar30;
  int5 iVar31;
  char cVar33;
  ulonglong uVar32;
  int iVar34;
  int iVar35;
  int iVar36;
  int iVar37;
  bool bVar38;
  int5 *piVar39;
  int local_28;
  int *local_20;
  int *local_18;
  
  uVar30 = 0;
  param_1[0x3c] = 0;
  if (param_1[0x5d] != param_1[0x5c]) {
    param_1[0x5c] = param_1[0x5d];
  }
  cVar33 = *(char *)((int)param_1 + 0x1dd);
  if ((cVar33 != (char)param_1[0x77]) || ((cVar33 == '\x01' && (DAT_11b00968 < DAT_08006638)))) {
    *(char *)(param_1 + 0x77) = cVar33;
    param_1[9] = param_1[0x4e];
    param_1[0x78] = param_2;
    param_1[0x79] = 0;
    param_1[0x7a] = param_1[0x69];
  }
  if (param_1[0x9d] == 0) {
    FUN_080b8c68(1);
  }
  else {
    uVar17 = param_1[0x61];
    uVar13 = param_1[0x4e];
    if (uVar17 != uVar13) {
      if ((0x180000 < uVar17) || (0x180000 < uVar13)) {
        uVar17 = 12000;
        param_1[0x61] = 12000;
        param_1[0x4e] = 12000;
        uVar13 = 12000;
      }
      if (uVar13 < uVar17) {
        iVar14 = FUN_0402287c(param_1[0x6c],param_1[0x4e]);
        param_1[0x7c] = iVar14 + param_1[0x7c];
      }
      uVar17 = param_1[0x61];
      param_1[0x62] = uVar17 >> 1;
      param_1[0xc4] = 400;
      param_1[0xc6] = 200;
      param_1[0xc5] = uVar17 - 400;
      param_1[199] = uVar17 - 200;
      param_1[0x4e] = uVar17;
    }
  }
  *(undefined1 *)((int)param_1 + 0x1ed) = *(undefined1 *)((int)param_1 + 0x1ee);
  iVar14 = param_1[2];
  iVar15 = param_1[0x72];
  if ((param_1[0xe0] == 4) &&
     (iVar24 = param_1[0x112],
     param_1[0x114] != iVar24 || (char)param_1[0x115] != (char)param_1[0x113])) {
    piVar39 = (int5 *)(param_1 + 0x114);
    iVar9 = *piVar39;
    iVar8 = *piVar39;
    iVar18 = param_1[0x113];
    lVar5 = (longlong)*piVar39 - (longlong)CONCAT14((char)iVar18,iVar24);
    lVar5 = (ulonglong)(lVar5 >= -0x8000000000 && 0x7ffffffffe >= lVar5) * lVar5 +
            (ulonglong)(lVar5 < -0x8000000000) * -0x8000000000 +
            (ulonglong)(0x7ffffffffe < lVar5) * 0x7fffffffff;
    lVar6 = -(longlong)(int5)lVar5;
    lVar6 = (ulonglong)(lVar6 >= -0x8000000000 && 0x7fffffffff >= lVar6) * lVar6 +
            (ulonglong)(lVar6 < -0x8000000000) * -0x8000000000 +
            (ulonglong)(0x7fffffffff < lVar6) * 0x7fffffffff;
    uVar11 = (int)lVar5;
    cVar33 = (char)((ulonglong)lVar5 >> 0x20);
    if ((longlong)(int5)lVar5 < 0) {
      uVar11 = (int)lVar6;
      cVar33 = (char)((ulonglong)lVar6 >> 0x20);
    }
    uVar11 = FUN_04020e98(uVar11,(int)cVar33,PTR_DAT_11b00cd0);
    piVar25 = param_1 + 0x117;
    iVar37 = 0x10;
    piVar26 = param_1 + 0x116;
    do {
      iVar31 = CONCAT14((char)iVar18,iVar24);
      if ((longlong)iVar31 != (longlong)iVar9) {
        lVar5 = (longlong)iVar31 + (longlong)CONCAT14(extraout_R1_B,uVar11);
        lVar5 = (ulonglong)(lVar5 >= -0x8000000000 && 0x7fffffffff >= lVar5) * lVar5 +
                (ulonglong)(lVar5 < -0x8000000000) * -0x8000000000 +
                (ulonglong)(0x7fffffffff < lVar5) * 0x7fffffffff;
        if ((longlong)iVar31 < (longlong)iVar9) {
          iVar18 = (int)(char)((ulonglong)lVar5 >> 0x20);
          iVar24 = (int)lVar5;
        }
        iVar31 = CONCAT14((char)iVar18,iVar24);
        lVar5 = (longlong)iVar31 - (longlong)CONCAT14(extraout_R1_B,uVar11);
        lVar5 = (ulonglong)(lVar5 >= -0x8000000000 && 0x7ffffffffe >= lVar5) * lVar5 +
                (ulonglong)(lVar5 < -0x8000000000) * -0x8000000000 +
                (ulonglong)(0x7ffffffffe < lVar5) * 0x7fffffffff;
        if ((longlong)iVar8 < (longlong)iVar31) {
          iVar18 = (int)(char)((ulonglong)lVar5 >> 0x20);
          iVar24 = (int)lVar5;
        }
      }
      uVar16 = (undefined1)iVar18;
      *piVar26 = iVar24;
      piVar27 = piVar26 + 2;
      if (uVar30 != 0) {
        uVar32 = (ZEXT48(piVar26) - (ulonglong)in_B0) + 8;
        if (uVar30 <= uVar32) {
          uVar32 = uVar32 - uVar30;
        }
        piVar27 = (int *)(in_B0 + (int)uVar32);
      }
      *(undefined1 *)piVar25 = uVar16;
      piVar25 = piVar25 + 2;
    } while ((iVar37 != 0) && (iVar37 = iVar37 + -1, piVar26 = piVar27, iVar37 != 0));
  }
  else {
    piVar26 = param_1 + 0x114;
    if (uVar30 != 0) {
      uVar32 = (ZEXT48(param_1) - (ulonglong)in_B0) + 0x450;
      if (uVar30 <= uVar32) {
        uVar32 = uVar32 - uVar30;
      }
      piVar26 = (int *)(in_B0 + (int)uVar32);
    }
    piVar25 = piVar26 + 1;
    if (uVar30 != 0) {
      uVar32 = (ZEXT48(piVar26) - (ulonglong)in_B0) + 4;
      if (uVar30 <= uVar32) {
        uVar32 = uVar32 - uVar30;
      }
      piVar25 = (int *)(in_B0 + (int)uVar32);
    }
    iVar24 = *piVar26;
    piVar26 = piVar25 + 1;
    if (uVar30 != 0) {
      uVar32 = (ZEXT48(piVar25) - (ulonglong)in_B0) + 4;
      if (uVar30 <= uVar32) {
        uVar32 = uVar32 - uVar30;
      }
      piVar26 = (int *)(in_B0 + (int)uVar32);
    }
    iVar18 = *piVar25;
    piVar25 = piVar26 + 1;
    iVar37 = 0x10;
    do {
      *piVar26 = iVar24;
      piVar27 = piVar26 + 2;
      if (uVar30 != 0) {
        uVar32 = (ZEXT48(piVar26) - (ulonglong)in_B0) + 8;
        if (uVar30 <= uVar32) {
          uVar32 = uVar32 - uVar30;
        }
        piVar27 = (int *)(in_B0 + (int)uVar32);
      }
      *(char *)piVar25 = (char)iVar18;
      piVar25 = piVar25 + 2;
    } while ((iVar37 != 0) && (iVar37 = iVar37 + -1, piVar26 = piVar27, iVar37 != 0));
    iVar24 = param_1[0x114];
    uVar16 = (undefined1)param_1[0x115];
  }
  param_1[0x112] = iVar24;
  *(undefined1 *)(param_1 + 0x113) = uVar16;
  if ((char)param_1[0x9e] == '\0') {
    piVar26 = param_1 + 0x18;
    piVar39 = (int5 *)(param_1 + 0x116);
    iVar24 = 0x10;
    do {
      param_1[0x99] = param_1[0x9a];
      if (*(char *)((int)param_1 + 0x34d) == '\0') {
        param_1[0x13] = 0;
        param_1[0x14] = 0;
        param_1[0x6c] = 0;
        param_1[0x7c] = 0;
        param_1[0xe7] = 0;
        param_1[0xe4] = 0;
        param_1[0x40] = 0;
        piVar26[0x14] = 0;
        piVar26[0xd0] = 0;
        piVar26[0xe0] = 0;
        param_1[0x28] = 3;
      }
      else if (*(char *)((int)param_1 + 0x34d) == '\x01') {
        iVar34 = param_1[0x4e];
        iVar18 = param_1[0x6c] + 1;
        iVar37 = 0;
        if (iVar34 != 0) {
          if (iVar18 < 0) {
            iVar37 = iVar18 + iVar34;
          }
          else {
            iVar37 = iVar18;
            if (iVar34 <= iVar18) {
              iVar37 = iVar18 - iVar34;
            }
          }
        }
        iVar34 = ((param_1[0x69] - param_1[0x9a]) - iVar14) - iVar15;
        iVar18 = iVar34 + iVar37 * *param_1;
        if (iVar18 < 0) {
          iVar18 = iVar18 + 0x180000;
        }
        else if (0x17ffff < iVar18) {
          iVar18 = iVar18 + -0x180000;
        }
        param_1[0x95] = iVar18;
        iVar34 = iVar34 + *param_1 * param_1[0x6c];
        if (iVar34 < 0) {
          iVar34 = iVar34 + 0x180000;
        }
        else if (0x17ffff < iVar34) {
          iVar34 = iVar34 + -0x180000;
        }
        iVar20 = param_1[0xdb];
        iVar35 = param_1[0x4f];
        param_1[0x96] = iVar34;
        piVar26[0x14] = param_1[0x40];
        iVar37 = -iVar35;
        iVar19 = *(int *)(iVar20 + iVar34 * 4);
        if (iVar35 == 0) {
          param_1[0x13] = iVar19;
          local_28 = *(int *)(iVar20 + 0x600000 + iVar34 * 4);
        }
        else {
          iVar37 = (iVar37 + 0x7fffffff) * (uint)!SCARRY4(iVar37,0x7fffffff) +
                   ((iVar37 < 0) + 0x7fffffff) * (uint)SCARRY4(iVar37,0x7fffffff);
          piVar25 = (int *)(iVar20 + iVar18 * 4);
          iVar18 = (int)((longlong)iVar19 * (longlong)iVar37 >> 0x1f);
          iVar19 = (int)((longlong)*piVar25 * (longlong)iVar35 >> 0x1f);
          param_1[0x13] =
               (iVar19 + iVar18) * (uint)!SCARRY4(iVar19,iVar18) +
               ((iVar19 < 0) + 0x7fffffff) * (uint)SCARRY4(iVar19,iVar18);
          iVar18 = (int)((longlong)*(int *)(iVar20 + 0x600000 + iVar34 * 4) * (longlong)iVar37 >>
                        0x1f);
          iVar37 = (int)((longlong)piVar25[0x180000] * (longlong)iVar35 >> 0x1f);
          local_28 = (iVar37 + iVar18) * (uint)!SCARRY4(iVar37,iVar18) +
                     ((iVar37 < 0) + 0x7fffffff) * (uint)SCARRY4(iVar37,iVar18);
        }
        uVar17 = param_1[0x6c];
        param_1[0x14] = local_28;
        if ((uint)param_1[0xc5] <= uVar17) {
          iVar37 = uVar17 - param_1[0xc5];
          iVar18 = ((param_1[0x69] - param_1[0x99]) - iVar14) - iVar15;
          iVar34 = iVar18 + ((uVar17 - param_1[0x4e]) + 1) * *param_1;
          iVar35 = 0;
          if (-1 < iVar37) {
            iVar35 = (uint)(399 < iVar37) * 399 + (uint)(iVar37 < 400) * iVar37;
          }
          param_1[0xc3] = iVar35;
          if (iVar34 < 0) {
            iVar34 = iVar34 + 0x180000;
          }
          else if (0x17ffff < iVar34) {
            iVar34 = iVar34 + -0x180000;
          }
          iVar18 = iVar18 + (uVar17 - param_1[0x4e]) * *param_1;
          param_1[0x97] = iVar34;
          if (iVar18 < 0) {
            iVar18 = iVar18 + 0x180000;
          }
          else if (0x17ffff < iVar18) {
            iVar18 = iVar18 + -0x180000;
          }
          iVar19 = param_1[0x4f];
          iVar37 = -iVar19;
          piVar25 = (int *)(param_1[0xdb] + iVar34 * 4);
          piVar27 = (int *)(param_1[0xdb] + iVar18 * 4);
          iVar37 = (iVar37 + 0x7fffffff) * (uint)!SCARRY4(iVar37,0x7fffffff) +
                   ((iVar37 < 0) + 0x7fffffff) * (uint)SCARRY4(iVar37,0x7fffffff);
          param_1[0x98] = iVar18;
          iVar18 = (int)((longlong)*piVar27 * (longlong)iVar37 >> 0x1f);
          iVar34 = (int)((longlong)*piVar25 * (longlong)iVar19 >> 0x1f);
          iVar18 = (iVar34 + iVar18) * (uint)!SCARRY4(iVar34,iVar18) +
                   ((iVar34 < 0) + 0x7fffffff) * (uint)SCARRY4(iVar34,iVar18);
          param_1[0x15] = iVar18;
          iVar37 = (int)((longlong)piVar27[0x180000] * (longlong)iVar37 >> 0x1f);
          iVar34 = (int)((longlong)piVar25[0x180000] * (longlong)iVar19 >> 0x1f);
          iVar37 = (iVar34 + iVar37) * (uint)!SCARRY4(iVar34,iVar37) +
                   ((iVar34 < 0) + 0x7fffffff) * (uint)SCARRY4(iVar34,iVar37);
          param_1[0x16] = iVar37;
          iVar18 = (int)((longlong)iVar18 * (longlong)(int)(&DAT_08002194)[iVar35] >> 0x1f);
          iVar34 = (int)((longlong)param_1[0x13] * (longlong)(int)(&DAT_080027d4)[iVar35] >> 0x1f);
          param_1[0x13] =
               (iVar34 + iVar18) * (uint)!SCARRY4(iVar34,iVar18) +
               ((iVar34 < 0) + 0x7fffffff) * (uint)SCARRY4(iVar34,iVar18);
          iVar18 = (int)((longlong)local_28 * (longlong)(int)(&DAT_080027d4)[iVar35] >> 0x1f);
          iVar37 = (int)((longlong)iVar37 * (longlong)(int)(&DAT_08002194)[iVar35] >> 0x1f);
          param_1[0x14] =
               (iVar18 + iVar37) * (uint)!SCARRY4(iVar18,iVar37) +
               ((iVar18 < 0) + 0x7fffffff) * (uint)SCARRY4(iVar18,iVar37);
        }
        piVar26[0xd0] = param_1[0x13];
        piVar26[0xe0] = param_1[0x14];
        if ((undefined *)param_1[0x112] == PTR_DAT_11b00cf0 && (char)param_1[0x113] == DAT_11b00cf4)
        {
          param_1[0x6c] = param_1[0x6c] + 1;
          puVar10 = (undefined *)param_1[0x55];
        }
        else {
          lVar5 = (longlong)*(int5 *)(param_1 + 0x55) + (longlong)*piVar39;
          lVar5 = (ulonglong)(lVar5 >= -0x8000000000 && 0x7fffffffff >= lVar5) * lVar5 +
                  (ulonglong)(lVar5 < -0x8000000000) * -0x8000000000 +
                  (ulonglong)(0x7fffffffff < lVar5) * 0x7fffffffff;
          puVar10 = (undefined *)lVar5;
          cVar33 = (char)((ulonglong)lVar5 >> 0x20);
          iVar18 = (int)cVar33;
          bVar38 = PTR_DAT_11b00ce8 <= puVar10;
          iVar18 = (DAT_11b00cec - iVar18) * (uint)!SBORROW4(DAT_11b00cec,iVar18) +
                   ((DAT_11b00cec < 0) + 0x7fffffff) * (uint)SBORROW4(DAT_11b00cec,iVar18);
          *(char *)(param_1 + 0x56) = cVar33;
          param_1[0x55] = (int)puVar10;
          if (bVar38 && iVar18 == 0 || iVar18 < 0) {
            uVar32 = (ulonglong)CONCAT14((char)param_1[0x56],puVar10);
            iVar18 = param_1[0x6c];
            do {
              iVar37 = 0;
              do {
                lVar5 = (longlong)(int5)uVar32 + (longlong)_PTR_DAT_11b00cd8;
                uVar32 = (ulonglong)(lVar5 >= -0x8000000000 && 0x7fffffffff >= lVar5) * lVar5 +
                         (ulonglong)(lVar5 < -0x8000000000) * -0x8000000000 +
                         (ulonglong)(0x7fffffffff < lVar5) * 0x7fffffffff;
                iVar18 = iVar18 + 1;
                puVar10 = (undefined *)uVar32;
                cVar33 = (char)(uVar32 >> 0x20);
                iVar34 = (int)cVar33;
                iVar34 = (DAT_11b00ce4 - iVar34) * (uint)!SBORROW4(DAT_11b00ce4,iVar34) +
                         ((DAT_11b00ce4 < 0) + 0x7fffffff) * (uint)SBORROW4(DAT_11b00ce4,iVar34);
                if ((puVar10 < PTR_DAT_11b00ce0 || iVar34 != 0) && -1 < iVar34) {
                  param_1[0x6c] = iVar18;
                  param_1[0x55] = (int)puVar10;
                  *(char *)(param_1 + 0x56) = cVar33;
                  goto LAB_080b9d2c;
                }
              } while ((iVar37 != 0) && (iVar37 = iVar37 + -1, iVar37 != 0));
            } while( true );
          }
        }
LAB_080b9d2c:
        param_1[0x4f] = (int)puVar10;
        iVar34 = param_1[0x4e];
        iVar37 = param_1[0x6c];
        iVar18 = 0;
        if (iVar34 != 0) {
          if (iVar37 < 0) {
            iVar18 = iVar37 + iVar34;
          }
          else {
            iVar18 = iVar37;
            if (iVar34 <= iVar37) {
              iVar18 = iVar37 - iVar34;
            }
          }
        }
        param_1[0x6c] = iVar18;
        if ((char)param_1[0x10d] == '\0') {
          if ((param_1[0x7c] == 0) && ((uint)param_1[0xe7] < 200)) {
            iVar18 = (&DAT_08003a94)[param_1[0xe7]];
            param_1[0x28] = 0;
            param_1[0x17] = iVar18;
          }
          else {
            if (param_1[0x7c] == (uint)*(byte *)((int)param_1 + 0x1ed)) {
              if ((uint)param_1[199] <= (uint)param_1[0xe7]) {
                uVar17 = param_1[0xe7] - param_1[199];
                if (200 < uVar17) {
                  uVar17 = 200;
                }
                iVar18 = (&DAT_08003db4)[uVar17];
                param_1[0x28] = 2;
                param_1[0x17] = iVar18;
                goto LAB_080b9d8a;
              }
            }
            param_1[0x17] = 0x7fffffff;
            param_1[0x28] = 1;
            iVar18 = 0x7fffffff;
          }
        }
        else {
          iVar37 = param_1[0x17];
          iVar18 = -DAT_11903344;
          iVar18 = (iVar37 + iVar18) * (uint)!SCARRY4(iVar37,iVar18) +
                   ((iVar37 < 0) + 0x7fffffff) * (uint)SCARRY4(iVar37,iVar18);
          param_1[0x17] = iVar18;
          if (iVar18 < 1) {
            param_1[0x17] = 0;
            *(undefined1 *)((int)param_1 + 0x34d) = 0;
            *(undefined1 *)(param_1 + 0x10d) = 0;
            param_1[0x9d] = 4;
            iVar18 = 0;
          }
        }
LAB_080b9d8a:
        iVar37 = param_1[0xe7];
        param_1[0xe7] = iVar37 + 1U;
        iVar34 = param_1[0x40];
        iVar35 = param_1[0x3f];
        *piVar26 = iVar18;
        param_1[0x40] =
             (iVar34 + iVar35) * (uint)!SCARRY4(iVar34,iVar35) +
             ((iVar34 < 0) + 0x7fffffff) * (uint)SCARRY4(iVar34,iVar35);
        if ((uint)param_1[0x4e] <= iVar37 + 1U) {
          param_1[0x44] = 0;
          param_1[0xe7] = 0;
          iVar18 = param_1[0x7c] + 1;
          param_1[0x7c] = iVar18;
          switch(param_1[0x81]) {
          case 0:
            if ((int)(uint)*(byte *)((int)param_1 + 0x1ed) < iVar18) {
              param_1[0x9d] = 0;
              FUN_080b8c68(param_1,param_2,1);
            }
            break;
          case 1:
            if ((int)(uint)*(byte *)((int)param_1 + 0x1ed) < iVar18) {
              param_1[0x7c] = 0;
              *(undefined1 *)((int)param_1 + 0x34d) = 0;
              param_1[0x9d] = 4;
            }
            break;
          case 2:
            param_1[0x7c] = 0;
            param_1[0x9d] = 4;
            break;
          case 3:
            if (param_1[0x9d] == 3) {
              param_1[0x9d] = 2;
            }
            if ((int)(uint)*(byte *)((int)param_1 + 0x1ed) < iVar18) {
              param_1[0x7c] = 0;
              *(undefined1 *)((int)param_1 + 0x34d) = 0;
              param_1[0x9d] = 4;
            }
          }
        }
      }
      iVar24 = iVar24 + -1;
      piVar26 = piVar26 + 1;
      piVar39 = piVar39 + 1;
    } while (iVar24 != 0);
  }
  else {
    param_1[0x109] = 0;
    *(undefined1 *)(param_1 + 0x10d) = 0;
    param_1[0x9d] = 1;
    *(undefined1 *)((int)param_1 + 0x34d) = 1;
    if ((param_1[5] != param_1[0x73]) && (param_1[7] == 0x7fffffff)) {
      param_1[7] = 0;
    }
    iVar15 = param_1[0xdb];
    iVar14 = param_1[0x4e];
    iVar24 = 0;
    iVar18 = 0x10;
    piVar26 = param_1 + 0xe8;
    do {
      iVar37 = param_1[7];
      param_1[9] = iVar14;
      if ((iVar37 < 0x7fffffff) &&
         (iVar37 = (iVar37 + 0xe56042) * (uint)!SCARRY4(iVar37,0xe56042) +
                   ((iVar37 < 0) + 0x7fffffff) * (uint)SCARRY4(iVar37,0xe56042), param_1[7] = iVar37
         , 0x7ffffffe < iVar37)) {
        param_1[7] = 0x7fffffff;
        param_1[5] = param_1[0x73];
      }
      iVar37 = param_1[5];
      piVar26[-0xd0] = 0x7fffffff;
      iVar37 = iVar24 + (param_2 - iVar37) + -0x10;
      if (iVar37 < 0) {
        iVar34 = iVar37 + 0x180000;
      }
      else {
        iVar34 = iVar37;
        if (0x17ffff < iVar37) {
          iVar34 = iVar37 + -0x180000;
        }
      }
      iVar34 = *(int *)(iVar15 + iVar34 * 4);
      param_1[0xb] = iVar34;
      if (iVar37 < 0) {
        iVar37 = iVar37 + 0x180000;
      }
      else if (0x17ffff < iVar37) {
        iVar37 = iVar37 + -0x180000;
      }
      iVar35 = param_1[7];
      iVar37 = *(int *)(iVar15 + 0x600000 + iVar37 * 4);
      param_1[0xc] = iVar37;
      if (iVar35 < 0x7fffffff) {
        iVar19 = iVar24 + (param_2 - param_1[0x73]) + -0x10;
        if (iVar19 < 0) {
          iVar20 = iVar19 + 0x180000;
        }
        else {
          iVar20 = iVar19;
          if (0x17ffff < iVar19) {
            iVar20 = iVar19 + -0x180000;
          }
        }
        iVar36 = -iVar35;
        iVar36 = (iVar36 + 0x7fffffff) * (uint)!SCARRY4(iVar36,0x7fffffff) +
                 ((iVar36 < 0) + 0x7fffffff) * (uint)SCARRY4(iVar36,0x7fffffff);
        iVar34 = (int)((longlong)iVar34 * (longlong)iVar36 >> 0x1f);
        iVar21 = *(int *)(iVar15 + iVar20 * 4);
        iVar20 = (int)((longlong)iVar21 * (longlong)iVar35 >> 0x1f);
        param_1[0xd] = iVar21;
        if (iVar19 < 0) {
          iVar19 = iVar19 + 0x180000;
        }
        else if (0x17ffff < iVar19) {
          iVar19 = iVar19 + -0x180000;
        }
        iVar37 = (int)((longlong)iVar37 * (longlong)iVar36 >> 0x1f);
        iVar19 = *(int *)(iVar15 + 0x600000 + iVar19 * 4);
        iVar35 = (int)((longlong)iVar19 * (longlong)iVar35 >> 0x1f);
        param_1[0xe] = iVar19;
        iVar34 = (iVar20 + iVar34) * (uint)!SCARRY4(iVar20,iVar34) +
                 ((iVar20 < 0) + 0x7fffffff) * (uint)SCARRY4(iVar20,iVar34);
        param_1[0xb] = iVar34;
        param_1[0xc] = (iVar35 + iVar37) * (uint)!SCARRY4(iVar35,iVar37) +
                       ((iVar35 < 0) + 0x7fffffff) * (uint)SCARRY4(iVar35,iVar37);
      }
      *piVar26 = iVar34;
      piVar26[0x10] = param_1[0xc];
      iVar24 = iVar24 + 1;
    } while ((iVar18 != 0) && (iVar18 = iVar18 + -1, piVar26 = piVar26 + 1, iVar18 != 0));
  }
  local_18 = param_1 + 0xf8;
  local_20 = param_1 + 0x18;
  piVar26 = param_1 + 0xe8;
  if ((char)param_1[0xf] != '\0') {
    iVar18 = param_1[0x5a];
    iVar37 = param_1[0x11];
    iVar15 = param_1[0x10];
    iVar14 = param_1[0x5e];
    iVar24 = param_1[0x5c];
    iVar34 = 0x10;
    piVar25 = local_18;
    piVar27 = piVar26;
    do {
      if (iVar14 == 0) {
        iVar15 = *piVar27;
        iVar37 = *piVar25;
      }
      iVar14 = iVar14 + 1;
      *piVar27 = iVar15;
      if (iVar24 <= iVar14) {
        iVar14 = 0;
      }
      piVar27[0x10] = iVar37;
      if (iVar18 != 0) {
        iVar35 = (uint)(iVar15 < 0) * -iVar15 + (uint)(-1 < iVar15) * iVar15;
        if (iVar18 < (int)(iVar35 - (uint)(iVar35 == -0x80000000))) {
          iVar35 = iVar18;
          if (iVar15 < 0) {
            iVar35 = -iVar18;
          }
          *piVar27 = iVar35 << param_1[0x5b];
        }
        iVar35 = (uint)(iVar37 < 0) * -iVar37 + (uint)(-1 < iVar37) * iVar37;
        if (iVar18 < (int)(iVar35 - (uint)(iVar35 == -0x80000000))) {
          iVar35 = iVar18;
          if (iVar37 < 0) {
            iVar35 = -iVar18;
          }
          piVar27[0x10] = iVar35 << param_1[0x5b];
        }
      }
      piVar25 = piVar25 + 1;
    } while ((iVar34 != 0) && (iVar34 = iVar34 + -1, piVar27 = piVar27 + 1, iVar34 != 0));
    param_1[0x5e] = iVar14;
    param_1[0x10] = iVar15;
    param_1[0x11] = iVar37;
  }
  if ((char)param_1[0x150] == '\0') {
    param_1[0x146] = param_1[0x145];
    if (*(char *)((int)param_1 + 0x589) == '\0') {
      iVar19 = param_1[0x14f];
      iVar20 = param_1[0x16a];
      iVar35 = param_1[0x14b];
      iVar34 = param_1[0x14a];
      iVar24 = param_1[0x158];
      iVar14 = param_1[0x157];
      iVar18 = param_1[0x152];
      iVar15 = param_1[0x151];
      iVar37 = param_1[0x168];
      iVar36 = 0x10;
      piVar25 = piVar26;
      do {
        if (iVar20 != iVar37) {
          if (iVar37 < iVar20) {
            iVar21 = param_1[0x146];
            iVar37 = (iVar37 + iVar21) * (uint)!SCARRY4(iVar37,iVar21) +
                     ((iVar37 < 0) + 0x7fffffff) * (uint)SCARRY4(iVar37,iVar21);
            iVar37 = (uint)(iVar37 < iVar20) * iVar37 + (uint)(iVar20 <= iVar37) * iVar20;
          }
          if (iVar20 < iVar37) {
            iVar21 = param_1[0x146];
            iVar37 = (iVar37 - iVar21) * (uint)!SBORROW4(iVar37,iVar21) +
                     ((iVar37 < 0) + 0x7fffffff) * (uint)SBORROW4(iVar37,iVar21);
            iVar37 = (uint)(iVar20 < iVar37) * iVar37 + (uint)(iVar37 <= iVar20) * iVar20;
          }
          param_1[0x169] = iVar20;
        }
        iVar2 = (iVar15 - iVar18) * (uint)!SBORROW4(iVar15,iVar18) +
                ((iVar15 < 0) + 0x7fffffff) * (uint)SBORROW4(iVar15,iVar18);
        iVar21 = (iVar14 - iVar24) * (uint)!SBORROW4(iVar14,iVar24) +
                 ((iVar14 < 0) + 0x7fffffff) * (uint)SBORROW4(iVar14,iVar24);
        iVar3 = (int)((longlong)iVar35 * (longlong)iVar21 >> 0x1f);
        iVar22 = *piVar25;
        iVar21 = (int)((longlong)iVar34 * (longlong)iVar21 >> 0x1f);
        iVar21 = (iVar21 + iVar3) * (uint)!SCARRY4(iVar21,iVar3) +
                 ((iVar21 < 0) + 0x7fffffff) * (uint)SCARRY4(iVar21,iVar3);
        iVar3 = (iVar22 - iVar15) * (uint)!SBORROW4(iVar22,iVar15) +
                ((iVar22 < 0) + 0x7fffffff) * (uint)SBORROW4(iVar22,iVar15);
        iVar23 = piVar25[0x10];
        iVar4 = (iVar23 - iVar14) * (uint)!SBORROW4(iVar23,iVar14) +
                ((iVar23 < 0) + 0x7fffffff) * (uint)SBORROW4(iVar23,iVar14);
        iVar7 = (int)((longlong)iVar34 * (longlong)iVar2 >> 0x1f);
        iVar4 = (int)((longlong)iVar37 *
                      (longlong)
                      (int)((iVar21 + iVar4) * (uint)!SCARRY4(iVar21,iVar4) +
                           ((iVar21 < 0) + 0x7fffffff) * (uint)SCARRY4(iVar21,iVar4)) >> 0x1f);
        iVar14 = (iVar14 + iVar4) * (uint)!SCARRY4(iVar14,iVar4) +
                 ((iVar14 < 0) + 0x7fffffff) * (uint)SCARRY4(iVar14,iVar4);
        iVar2 = (int)((longlong)iVar35 * (longlong)iVar2 >> 0x1f);
        iVar2 = (iVar7 + iVar2) * (uint)!SCARRY4(iVar7,iVar2) +
                ((iVar7 < 0) + 0x7fffffff) * (uint)SCARRY4(iVar7,iVar2);
        iVar3 = (int)((longlong)iVar37 *
                      (longlong)
                      (int)((iVar2 + iVar3) * (uint)!SCARRY4(iVar2,iVar3) +
                           ((iVar2 < 0) + 0x7fffffff) * (uint)SCARRY4(iVar2,iVar3)) >> 0x1f);
        iVar15 = (iVar15 + iVar3) * (uint)!SCARRY4(iVar15,iVar3) +
                 ((iVar15 < 0) + 0x7fffffff) * (uint)SCARRY4(iVar15,iVar3);
        iVar3 = (int)((longlong)iVar37 *
                      (longlong)
                      (int)((iVar14 - iVar24) * (uint)!SBORROW4(iVar14,iVar24) +
                           ((iVar14 < 0) + 0x7fffffff) * (uint)SBORROW4(iVar14,iVar24)) >> 0x1f);
        iVar4 = (int)((longlong)iVar37 *
                      (longlong)
                      (int)((iVar15 - iVar18) * (uint)!SBORROW4(iVar15,iVar18) +
                           ((iVar15 < 0) + 0x7fffffff) * (uint)SBORROW4(iVar15,iVar18)) >> 0x1f);
        iVar24 = (iVar24 + iVar3) * (uint)!SCARRY4(iVar24,iVar3) +
                 ((iVar24 < 0) + 0x7fffffff) * (uint)SCARRY4(iVar24,iVar3);
        iVar18 = (iVar18 + iVar4) * (uint)!SCARRY4(iVar18,iVar4) +
                 ((iVar18 < 0) + 0x7fffffff) * (uint)SCARRY4(iVar18,iVar4);
        if (iVar19 == 0) {
          *piVar25 = iVar18;
          piVar25[0x10] = iVar24;
        }
        else if (iVar19 == 1) {
          piVar25[0x10] =
               (iVar23 - iVar24) * (uint)!SBORROW4(iVar23,iVar24) +
               ((iVar23 < 0) + 0x7fffffff) * (uint)SBORROW4(iVar23,iVar24);
          *piVar25 = (iVar22 - iVar18) * (uint)!SBORROW4(iVar22,iVar18) +
                     ((iVar22 < 0) + 0x7fffffff) * (uint)SBORROW4(iVar22,iVar18);
        }
        else if (iVar19 == 2) {
          piVar25[0x10] =
               (iVar14 - iVar24) * (uint)!SBORROW4(iVar14,iVar24) +
               ((iVar14 < 0) + 0x7fffffff) * (uint)SBORROW4(iVar14,iVar24);
          *piVar25 = (iVar15 - iVar18) * (uint)!SBORROW4(iVar15,iVar18) +
                     ((iVar15 < 0) + 0x7fffffff) * (uint)SBORROW4(iVar15,iVar18);
        }
      } while ((iVar36 != 0) && (iVar36 = iVar36 + -1, piVar25 = piVar25 + 1, iVar36 != 0));
      param_1[0x157] = iVar14;
      param_1[0x160] = iVar2;
      param_1[0x151] = iVar15;
      param_1[0x152] = iVar18;
      param_1[0x158] = iVar24;
      param_1[0x169] = param_1[0x16a];
      param_1[0x168] = param_1[0x16a];
      param_1[0x161] = iVar21;
    }
  }
  else if (((char)param_1[0x150] == '\x01') &&
          (param_1[0x146] = param_1[0x145], *(char *)((int)param_1 + 0x589) == '\0')) {
    piVar25 = param_1 + 0xf8;
    if (uVar30 != 0) {
      uVar32 = (ZEXT48(param_1) - (ulonglong)in_B0) + 0x3e0;
      if (uVar30 <= uVar32) {
        uVar32 = uVar32 - uVar30;
      }
      piVar25 = (int *)(in_B0 + (int)uVar32);
    }
    iVar18 = param_1[0x158];
    iVar15 = param_1[0x157];
    iVar24 = param_1[0x152];
    iVar14 = param_1[0x151];
    iVar37 = param_1[0x168];
    iVar34 = param_1[0x16a];
    iVar35 = 0x10;
    piVar27 = piVar26;
    do {
      if (iVar34 != iVar37) {
        if (iVar37 < iVar34) {
          iVar19 = param_1[0x146];
          iVar37 = (iVar37 + iVar19) * (uint)!SCARRY4(iVar37,iVar19) +
                   ((iVar37 < 0) + 0x7fffffff) * (uint)SCARRY4(iVar37,iVar19);
          iVar37 = (uint)(iVar37 < iVar34) * iVar37 + (uint)(iVar34 <= iVar37) * iVar34;
        }
        if (iVar34 < iVar37) {
          iVar19 = param_1[0x146];
          iVar37 = (iVar37 - iVar19) * (uint)!SBORROW4(iVar37,iVar19) +
                   ((iVar37 < 0) + 0x7fffffff) * (uint)SBORROW4(iVar37,iVar19);
          iVar37 = (uint)(iVar34 < iVar37) * iVar37 + (uint)(iVar37 <= iVar34) * iVar34;
        }
        param_1[0x169] = iVar34;
      }
      iVar19 = *piVar27;
      piVar28 = piVar25 + 1;
      if (uVar30 != 0) {
        uVar32 = (ZEXT48(piVar25) - (ulonglong)in_B0) + 4;
        if (uVar30 <= uVar32) {
          uVar32 = uVar32 - uVar30;
        }
        piVar28 = (int *)(in_B0 + (int)uVar32);
      }
      iVar20 = *piVar25;
      iVar19 = (int)((longlong)iVar37 *
                     (longlong)
                     (int)((iVar19 - iVar14) * (uint)!SBORROW4(iVar19,iVar14) +
                          ((iVar19 < 0) + 0x7fffffff) * (uint)SBORROW4(iVar19,iVar14)) >> 0x1f);
      iVar14 = (iVar14 + iVar19) * (uint)!SCARRY4(iVar14,iVar19) +
               ((iVar14 < 0) + 0x7fffffff) * (uint)SCARRY4(iVar14,iVar19);
      iVar19 = (int)((longlong)iVar37 *
                     (longlong)
                     (int)((iVar20 - iVar15) * (uint)!SBORROW4(iVar20,iVar15) +
                          ((iVar20 < 0) + 0x7fffffff) * (uint)SBORROW4(iVar20,iVar15)) >> 0x1f);
      iVar15 = (iVar15 + iVar19) * (uint)!SCARRY4(iVar15,iVar19) +
               ((iVar15 < 0) + 0x7fffffff) * (uint)SCARRY4(iVar15,iVar19);
      iVar19 = (int)((longlong)iVar37 *
                     (longlong)
                     (int)((iVar14 - iVar24) * (uint)!SBORROW4(iVar14,iVar24) +
                          ((iVar14 < 0) + 0x7fffffff) * (uint)SBORROW4(iVar14,iVar24)) >> 0x1f);
      iVar24 = (iVar24 + iVar19) * (uint)!SCARRY4(iVar24,iVar19) +
               ((iVar24 < 0) + 0x7fffffff) * (uint)SCARRY4(iVar24,iVar19);
      iVar19 = (int)((longlong)iVar37 *
                     (longlong)
                     (int)((iVar15 - iVar18) * (uint)!SBORROW4(iVar15,iVar18) +
                          ((iVar15 < 0) + 0x7fffffff) * (uint)SBORROW4(iVar15,iVar18)) >> 0x1f);
      *piVar27 = iVar24;
      iVar18 = (iVar18 + iVar19) * (uint)!SCARRY4(iVar18,iVar19) +
               ((iVar18 < 0) + 0x7fffffff) * (uint)SCARRY4(iVar18,iVar19);
      piVar27[0x10] = iVar18;
    } while ((iVar35 != 0) &&
            (iVar35 = iVar35 + -1, piVar27 = piVar27 + 1, piVar25 = piVar28, iVar35 != 0));
    param_1[0x151] = iVar14;
    param_1[0x157] = iVar15;
    param_1[0x152] = iVar24;
    param_1[0x164] = iVar24;
    param_1[0x165] = iVar18;
    param_1[0x158] = iVar18;
    param_1[0x169] = param_1[0x16a];
    param_1[0x168] = param_1[0x16a];
  }
  iVar15 = DAT_11903354;
  iVar14 = DAT_11903350;
  switch(param_1[0x109]) {
  case 1:
    piVar27 = param_1 + 0x2c;
    piVar25 = param_1 + 0x2c;
    if (uVar30 != 0) {
      uVar32 = (ZEXT48(param_1) - (ulonglong)in_B0) + 0xb0;
      if (uVar30 <= uVar32) {
        uVar32 = uVar32 - uVar30;
      }
      piVar25 = (int *)(in_B0 + (int)uVar32);
    }
    piVar28 = piVar25 + 1;
    if (uVar30 != 0) {
      uVar32 = (ZEXT48(piVar25) - (ulonglong)in_B0) + 4;
      if (uVar30 <= uVar32) {
        uVar32 = uVar32 - uVar30;
      }
      piVar28 = (int *)(in_B0 + (int)uVar32);
    }
    iVar14 = -*piVar25;
    iVar15 = 0xf;
    piVar25 = piVar27;
    do {
      iVar24 = iVar14 + 0x7fffffff;
      bVar38 = SCARRY4(iVar14,0x7fffffff);
      bVar1 = iVar14 < 0;
      piVar29 = piVar28 + 1;
      if (uVar30 != 0) {
        uVar32 = (ZEXT48(piVar28) - (ulonglong)in_B0) + 4;
        if (uVar30 <= uVar32) {
          uVar32 = uVar32 - uVar30;
        }
        piVar29 = (int *)(in_B0 + (int)uVar32);
      }
      iVar14 = -*piVar28;
      *piVar25 = iVar24 * (uint)!bVar38 + (bVar1 + 0x7fffffff) * (uint)bVar38;
      piVar25 = piVar25 + 1;
    } while ((iVar15 != 0) && (iVar15 = iVar15 + -1, piVar28 = piVar29, iVar15 != 0));
    *piVar25 = (iVar14 + 0x7fffffff) * (uint)!SCARRY4(iVar14,0x7fffffff) +
               ((iVar14 < 0) + 0x7fffffff) * (uint)SCARRY4(iVar14,0x7fffffff);
    rom_vec_0401ed14(piVar27,piVar26,0x10);
    rom_vec_0401ed14(local_18,piVar27,0x10);
    break;
  case 2:
    piVar27 = param_1 + 0x2c;
    piVar25 = param_1 + 0x2c;
    if (uVar30 != 0) {
      uVar32 = (ZEXT48(param_1) - (ulonglong)in_B0) + 0xb0;
      if (uVar30 <= uVar32) {
        uVar32 = uVar32 - uVar30;
      }
      piVar25 = (int *)(in_B0 + (int)uVar32);
    }
    piVar28 = param_1 + 0x2d;
    iVar15 = *piVar27;
    iVar24 = *piVar28;
    iVar14 = iVar15 * 2;
    if (0x3fffffff < iVar15) {
      iVar14 = iVar15 * -2 + -2;
    }
    iVar15 = iVar24 * 2;
    *piVar25 = iVar14;
    piVar29 = piVar25 + 1;
    if (uVar30 != 0) {
      uVar32 = (ZEXT48(piVar25) - (ulonglong)in_B0) + 4;
      if (uVar30 <= uVar32) {
        uVar32 = uVar32 - uVar30;
      }
      piVar29 = (int *)(in_B0 + (int)uVar32);
    }
    iVar14 = 7;
    do {
      piVar25 = piVar28 + 1;
      piVar28 = piVar28 + 2;
      iVar18 = *piVar25;
      if (0x3fffffff < iVar24) {
        iVar15 = -2 - iVar15;
      }
      *piVar29 = iVar15;
      piVar25 = piVar29 + 1;
      if (uVar30 != 0) {
        uVar32 = (ZEXT48(piVar29) - (ulonglong)in_B0) + 4;
        if (uVar30 <= uVar32) {
          uVar32 = uVar32 - uVar30;
        }
        piVar25 = (int *)(in_B0 + (int)uVar32);
      }
      iVar24 = *piVar28;
      iVar37 = iVar18 * 2;
      if (0x3fffffff < iVar18) {
        iVar37 = iVar18 * -2 + -2;
      }
      iVar15 = iVar24 * 2;
      *piVar25 = iVar37;
      piVar29 = piVar25 + 1;
      if (uVar30 != 0) {
        uVar32 = (ZEXT48(piVar25) - (ulonglong)in_B0) + 4;
        if (uVar30 <= uVar32) {
          uVar32 = uVar32 - uVar30;
        }
        piVar29 = (int *)(in_B0 + (int)uVar32);
      }
    } while ((iVar14 != 0) && (iVar14 = iVar14 + -1, iVar14 != 0));
    if (0x3fffffff < iVar24) {
      iVar15 = iVar24 * -2 + -2;
    }
    *piVar29 = iVar15;
    rom_vec_0401ed14(piVar27,piVar26,0x10);
    rom_vec_0401ed14(local_18,piVar27,0x10);
    break;
  case 3:
    rom_vec_0401ed14(param_1 + 0x2c,piVar26,0x10);
    rom_vec_0401ed14(param_1 + 0x2c,local_18,0x10);
    break;
  case 4:
    piVar27 = param_1 + 0x2c;
    iVar14 = 0x10;
    piVar25 = piVar27;
    do {
      iVar15 = *piVar25;
      if (iVar15 < 0x20000000) {
        iVar24 = rom_0401cca4(iVar15 * 4);
      }
      else {
        iVar24 = 0x7fffffff;
        if (iVar15 != 0x20000000) {
          if (iVar15 < 0x60000000) {
            iVar24 = rom_0401cca4(iVar15 * 4);
            iVar24 = -iVar24;
          }
          else {
            iVar24 = rom_0401cca4(iVar15 * 4);
          }
        }
      }
      *piVar25 = iVar24;
      piVar25 = piVar25 + 1;
      iVar14 = iVar14 + -1;
    } while (iVar14 != 0);
    rom_vec_0401ed14(piVar27,piVar26,0x10);
    rom_vec_0401ed14(local_18,piVar27,0x10);
    break;
  case 10:
    piVar27 = param_1 + 0x2c;
    iVar24 = 0x10;
    piVar25 = piVar27;
    do {
      iVar18 = *piVar25;
      if (iVar18 < iVar14) {
        iVar37 = iVar18 << 3;
      }
      else {
        iVar37 = 0x7fffffff;
        if (iVar15 < iVar18) {
          iVar37 = iVar18 * -8 + -2;
        }
      }
      *piVar25 = iVar37;
      piVar25 = piVar25 + 1;
    } while ((iVar24 != 0) && (iVar24 = iVar24 + -1, iVar24 != 0));
    rom_vec_0401ed14(piVar27,piVar26,0x10);
    rom_vec_0401ed14(local_18,piVar27,0x10);
  }
  rom_vec_0401ed14(piVar26,local_20,piVar26,0x10);
  rom_vec_0401ed14(local_18,local_20,local_18,0x10);
  rom_vec_0401eb70(piVar26,param_1[0x4c],piVar26,0x10);
  rom_vec_0401eb70(local_18,param_1[0x4d],local_18,0x10);
  fVar12 = fr32_to_f(param_1[0x40]);
  param_1[0xe4] = (int)fVar12;
  return;
}



